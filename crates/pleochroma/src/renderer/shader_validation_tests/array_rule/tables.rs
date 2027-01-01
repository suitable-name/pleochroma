//! The per-ray arrays that live in module-scope private tables, one test per table. Each test
//! checks the IR of every scanned unit: no function names the value as a local or a parameter,
//! the records do not carry it, and the table is a private global with an initialiser. This is
//! a child of `shader_array_rule_tests`.

use std::sync::{LazyLock, OnceLock};

use super::super::module_cache::{DeclarationIndex, ValidatedModule, declaration_index};

use naga::{AddressSpace, TypeInner};

use super::{
    super::perf_pins::{body, code, has},
    ArrayRuleKind, ArrayRuleViolation, array_rule_violations, scanned_units, validated,
    violations_of,
};
use crate::optics::{
    absorption::{AbsorptionBand, BandShape},
    raytracer::spectral_absorption,
};

/// The unit the table must be declared and used in.
const MEGAKERNEL_UNIT: &str = "spectral_transport.generated.wgsl";

/// A scanned unit, parsed and validated once, with its array-rule violations computed on first use.
struct Scanned {
    unit: &'static str,
    source: &'static str,
    validated: ValidatedModule,
    index: DeclarationIndex,
    violations: OnceLock<Vec<ArrayRuleViolation>>,
}

impl Scanned {
    /// Parses and validates `source` once.
    fn new(unit: &'static str, source: &'static str) -> Self {
        Self {
            unit,
            source,
            validated: validated(unit, source),
            index: declaration_index(unit, source),
            violations: OnceLock::new(),
        }
    }

    fn module(&self) -> &naga::Module {
        &self.validated.0
    }

    fn declares(&self, name: &str) -> bool {
        self.index.declares_callable(name)
    }

    /// The breaches of the array rule in this unit, scanned once.
    fn violations(&self) -> &[ArrayRuleViolation] {
        self.violations
            .get_or_init(|| violations_of(self.unit, self.source, self.module(), &self.validated.1))
    }
}

/// Every scanned unit, built and validated once.
fn scan_all() -> &'static [Scanned] {
    static SCAN: LazyLock<Vec<Scanned>> = LazyLock::new(|| {
        scanned_units()
            .iter()
            .map(|(unit, source)| Scanned::new(unit, source))
            .collect()
    });
    &SCAN
}

/// The megakernel unit of `scan`.
fn megakernel(scan: &[Scanned]) -> &Scanned {
    scan.iter()
        .find(|s| s.unit == MEGAKERNEL_UNIT)
        .unwrap_or_else(|| panic!("{MEGAKERNEL_UNIT} is scanned"))
}

/// The table is declared in at least this many scanned units: every unit that includes the
/// transport prelude.
const MIN_UNITS_WITH_TABLE: usize = 20;

/// Asserts that the arrays called `names` are no function-scope locals or parameters in any
/// scanned unit, that the records `structs` (name, member) lack the member, and that the private
/// global `table` of type `table_ty` with an initialiser exists in the megakernel unit and in at
/// least [`MIN_UNITS_WITH_TABLE`] units.
fn assert_moved_to_table(
    scan: &[Scanned],
    names: &[&str],
    structs: &[(&str, &str)],
    table: &str,
    table_ty: &str,
) {
    assert!(scan.len() > 30, "only {} units are scanned", scan.len());
    let mut with_table = 0usize;
    for scanned in scan {
        let unit = scanned.unit;
        let module = scanned.module();
        for violation in scanned.violations() {
            let listed = violation
                .name
                .as_deref()
                .is_some_and(|n| names.contains(&n));
            let by_form = matches!(
                violation.kind,
                ArrayRuleKind::Local | ArrayRuleKind::Argument
            );
            assert!(!(listed && by_form), "{violation}");
        }
        for (record, member) in structs {
            for (_, ty) in module.types.iter() {
                if let TypeInner::Struct { members, .. } = &ty.inner
                    && ty.name.as_deref() == Some(*record)
                {
                    assert!(
                        members.iter().all(|m| m.name.as_deref() != Some(*member)),
                        "{unit}: {record} has the member {member}"
                    );
                }
            }
        }
        let global = module
            .global_variables
            .iter()
            .find(|(_, g)| g.name.as_deref() == Some(table));
        if let Some((_, g)) = global {
            with_table += 1;
            assert_eq!(g.space, AddressSpace::Private, "{unit}: {table} space");
            assert!(g.init.is_some(), "{unit}: {table} has no initialiser");
            let ty = super::type_name(module, g.ty);
            assert_eq!(ty, table_ty, "{unit}: {table} type");
        } else if unit == MEGAKERNEL_UNIT {
            panic!("{unit} declares no {table}");
        }
    }
    assert!(
        with_table >= MIN_UNITS_WITH_TABLE,
        "{table} is declared in {with_table} units"
    );
    // Floor: the form the rule reports, under the first name, is still reported.
    let probe = format!(
        "fn f({}: array<f32, 8>) -> f32 {{ return {}[0]; }}\n@compute @workgroup_size(1) fn main() {{ _ = f(array<f32, 8>()); }}",
        names[0], names[0]
    );
    let found = array_rule_violations("probe", &probe);
    assert!(
        found
            .iter()
            .any(|v| v.name.as_deref() == Some(names[0]) && v.kind == ArrayRuleKind::Argument),
        "the scanner misses an array parameter named {}",
        names[0]
    );
}

/// The megakernel unit's comment-free text.
fn megakernel_code(scan: &[Scanned]) -> String {
    code(megakernel(scan).source)
}

/// The channel wavelengths are the private table `RAY_LAMBDAS`: no function holds,
/// passes or returns them, the bounce and generated-ray records lack them, and the ray generator
/// writes the table in a loop over the channels. A build that keeps the wavelengths in a local
/// array of the entry point, passed by pointer to the bounce functions, fails every check.
#[test]
fn the_channel_wavelengths_live_in_one_private_table() {
    let scan = scan_all();
    assert_moved_to_table(
        scan,
        &["lambdas", "local_lambdas", "hg_lambdas", "lam"],
        &[("BounceRay", "lambdas"), ("GeneratedRay", "lambdas")],
        "RAY_LAMBDAS",
        "array<f32, 8>",
    );
    let text = megakernel_code(scan);
    for gone in ["(*s).lambdas", "s.lambdas", "gen.lambdas"] {
        assert!(!text.contains(gone), "`{gone}` is still read");
    }
    assert!(
        text.matches("RAY_LAMBDAS[").count() >= 10,
        "the table is barely read"
    );
    let generate = body(&text, "transport_generate_ray");
    let write = generate
        .find("RAY_LAMBDAS[")
        .expect("transport_generate_ray writes the table");
    let before = &generate[..write];
    let loop_at = before.rfind("for (").expect("the write is in a loop");
    assert!(
        before[loop_at..].contains("8u") || before[loop_at..].contains("NUM_CHANNELS"),
        "the loop is not over the channels"
    );
}

/// The library functions whose Stokes vectors and path pdfs the tables now carry.
const STOKES_FREE_FUNCTIONS: [&str; 5] = [
    "maybe_scatter_or_extinguish",
    "maybe_scatter_oriented",
    "maybe_scatter_oriented_bragg",
    "collect_leaf_weight",
    "zoned_interior_absorption",
];

/// The Stokes vectors and the path pdfs, the arrays the zoned-opal constructs
/// (`zoned_interior_absorption`, the scatter and absorption paths) must not copy into locals and
/// pass by pointer, are the private tables `RAY_STOKES` and `RAY_PATH_PDF`. No function holds,
/// passes or returns them, the bounce record lacks them, the library functions take no pointer
/// and no such array, and every entry point resets both tables in a loop before its first bounce.
/// A build that keeps `local_stokes` copies or the pointer parameters fails the checks.
#[test]
fn the_stokes_and_path_pdf_live_in_private_tables() {
    let scan = scan_all();
    assert_moved_to_table(
        scan,
        &["stokes", "local_stokes", "hg_stokes"],
        &[("BounceRay", "stokes")],
        "RAY_STOKES",
        "array<vec4<f32>, 8>",
    );
    assert_moved_to_table(
        scan,
        &["path_pdf", "local_path_pdf", "hg_path_pdf"],
        &[("BounceRay", "path_pdf")],
        "RAY_PATH_PDF",
        "array<f32, 8>",
    );
    let text = megakernel_code(scan);
    let gone = [
        "local_stokes",
        "local_path_pdf",
        "(*s).stokes",
        "(*s).path_pdf",
    ];
    for needle in gone {
        assert!(
            !text.contains(needle),
            "the megakernel still holds `{needle}`"
        );
    }
    let mut event_units = 0usize;
    for scanned in scan {
        let unit = scanned.unit;
        if !unit.starts_with("ew_") {
            continue;
        }
        event_units += 1;
        let unit_code = code(scanned.source);
        for needle in gone {
            assert!(!unit_code.contains(needle), "{unit} still holds `{needle}`");
        }
    }
    assert!(
        event_units >= 10,
        "only {event_units} event units are scanned"
    );

    let module = megakernel(scan).module();
    for name in &STOKES_FREE_FUNCTIONS[..4] {
        assert!(
            assert_no_stokes_argument(module, name),
            "{MEGAKERNEL_UNIT} declares no {name}"
        );
    }
    let declaring = scan
        .iter()
        .filter(|s| s.declares("zoned_interior_absorption"))
        .filter(|s| assert_no_stokes_argument(s.module(), STOKES_FREE_FUNCTIONS[4]))
        .count();
    assert!(declaring > 0, "no unit declares zoned_interior_absorption");

    let main = body(&text, "transport_main");
    let first_bounce = ["transport_bounce_step(", "transport_bounce_front("]
        .iter()
        .filter_map(|call| main.find(call))
        .min()
        .expect("transport_main runs the bounce step");
    for table in ["RAY_STOKES[", "RAY_PATH_PDF["] {
        let write = main
            .find(table)
            .unwrap_or_else(|| panic!("transport_main never writes {table}"));
        assert!(
            write < first_bounce,
            "{table} is written after the first bounce"
        );
        assert!(
            main[..write].rfind("for (").is_some(),
            "{table} is not written in a loop"
        );
    }
}

/// Whether `module` declares the function `name`, asserting it has no pointer argument, no
/// argument holding an array of `vec4<f32>` and none called `stokes` or `path_pdf`.
fn assert_no_stokes_argument(module: &naga::Module, name: &str) -> bool {
    let Some((_, function)) = module
        .functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some(name))
    else {
        return false;
    };
    for argument in &function.arguments {
        let ty = &module.types[argument.ty].inner;
        assert!(
            !matches!(
                ty,
                TypeInner::Pointer { .. } | TypeInner::ValuePointer { .. }
            ),
            "{name} takes a pointer argument"
        );
        assert!(
            !super::type_name(module, argument.ty).contains("array<vec4<f32>"),
            "{name} takes an array of vec4"
        );
        assert!(
            !matches!(argument.name.as_deref(), Some("stokes" | "path_pdf")),
            "{name} takes the argument {:?}",
            argument.name
        );
    }
    true
}

/// The text of `06_nee_sampling.wgsl`.
const NEE_SAMPLING: &str = include_str!("../../shaders/transport_bounce/06_nee_sampling.wgsl");

/// The text of `09_finalize_and_ray_gen.wgsl`.
const FINALIZE: &str = include_str!("../../shaders/transport_bounce/09_finalize_and_ray_gen.wgsl");

/// The units of `scan` whose source declares the function `name`.
fn units_declaring<'a>(scan: &'a [Scanned], name: &str) -> Vec<&'a Scanned> {
    scan.iter().filter(|s| s.declares(name)).collect()
}
/// Asserts that the function `name` of every unit in `units` has no pointer argument and no
/// argument that is or holds an array. Panics when a unit lacks the function in its IR.
fn assert_no_array_or_pointer_argument(units: &[&Scanned], name: &str) {
    assert!(!units.is_empty(), "no unit declares {name}");
    for scanned in units {
        let unit = &scanned.unit;
        let module = scanned.module();
        let (_, function) = module
            .functions
            .iter()
            .find(|(_, f)| f.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{unit}: the IR has no {name}"));
        for argument in &function.arguments {
            let ty = &module.types[argument.ty].inner;
            assert!(
                !matches!(
                    ty,
                    TypeInner::Pointer { .. } | TypeInner::ValuePointer { .. }
                ),
                "{unit}: {name} takes the pointer {:?}",
                argument.name
            );
            assert!(
                !super::holds_array(module, argument.ty),
                "{unit}: {name} takes the array {:?}",
                argument.name
            );
        }
    }
}

/// The index of the last `needle` in `text`, panicking when it is absent.
fn last_at(text: &str, needle: &str) -> usize {
    text.rfind(needle)
        .unwrap_or_else(|| panic!("`{needle}` is missing"))
}

/// Asserts that the last write of `INTEGRATE_IN` in `function` stands before the integrator call
/// and sits in a loop over the eight channels.
fn assert_scratch_written_before_the_call(source: &str, function: &str) {
    let text = body(source, function);
    let write = last_at(&text, "INTEGRATE_IN[");
    let call = last_at(&text, "integrate_channels_to_xyz_family(");
    assert!(
        write < call,
        "{function} writes INTEGRATE_IN after the call"
    );
    let before = &text[..write];
    let loop_at = before
        .rfind("for (")
        .unwrap_or_else(|| panic!("{function} writes INTEGRATE_IN outside a loop"));
    assert!(
        before[loop_at..].contains("8u") || before[loop_at..].contains("NUM_CHANNELS"),
        "{function}: the write is not in a loop over the channels"
    );
}

/// The radiance, the split radiance and the compat masks are the
/// private tables `RAY_RADIANCE`, `RAY_SPLIT_RADIANCE` and `RAY_COMPAT`; the integrator reads the
/// scratch table `INTEGRATE_IN`. No function holds, passes or returns the arrays, the bounce
/// record lacks them, and `transport_finalize_ray`, `integrate_channels_to_xyz_family`,
/// `nee_contribution_ground`, and `pcc_finalize` take no array and no
/// pointer. A build that keeps `local_radiance`, a by-value `compat` or a `nee_deposit` array
/// fails these checks.
#[test]
fn the_radiance_and_compat_live_in_private_tables_and_the_finalizers_take_no_array() {
    let scan = scan_all();
    assert_moved_to_table(
        scan,
        &["radiance", "local_radiance"],
        &[("BounceRay", "radiance")],
        "RAY_RADIANCE",
        "array<f32, 8>",
    );
    assert_moved_to_table(
        scan,
        &["split_radiance", "local_split_radiance"],
        &[("BounceRay", "split_radiance")],
        "RAY_SPLIT_RADIANCE",
        "array<f32, 8>",
    );
    assert_moved_to_table(
        scan,
        &["compat", "local_compat", "hg_compat"],
        &[("BounceRay", "compat")],
        "RAY_COMPAT",
        "array<u32, 8>",
    );
    for scanned in scan {
        let named = scanned
            .violations()
            .iter()
            .any(|v| v.name.as_deref() == Some("nee_deposit") && v.kind == ArrayRuleKind::Local);
        assert!(!named, "{}: a local array nee_deposit", scanned.unit);
    }
    assert!(
        megakernel_code(scan)
            .contains("var<private> INTEGRATE_IN: array<f32, 8> = array<f32, 8>();"),
        "the megakernel unit declares no private INTEGRATE_IN"
    );
    for name in [
        "transport_finalize_ray",
        "integrate_channels_to_xyz_family",
        "nee_contribution_ground",
    ] {
        assert_no_array_or_pointer_argument(&units_declaring(scan, name), name);
    }
    assert_scratch_written_before_the_call(NEE_SAMPLING, "nee_contribution_hg_scatter");
    assert_scratch_written_before_the_call(FINALIZE, "transport_finalize_ray");
}

/// `pcc_finalize` has scalar parameters only and exactly the two
/// path-cache completion units (the shipped one and the optics-table variant) declare it; in each
/// the generator's anchor still matches and swaps the finalizer call of `transport_main`.
#[cfg(feature = "gpu")]
#[test]
fn the_path_cache_finalizer_takes_no_array_and_its_anchor_matches() {
    let units = units_declaring(scan_all(), "pcc_finalize");
    let mut names: Vec<&str> = units.iter().map(|s| s.unit).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["path cache completion", "path cache completion tables"],
        "units declaring pcc_finalize"
    );
    assert_no_array_or_pointer_argument(&units, "pcc_finalize");
    for scanned in &units {
        let main = body(scanned.source, "transport_main");
        assert!(
            main.contains("pcc_finalize(idx, path_escaped, nee_xyz);"),
            "{}: transport_main does not call pcc_finalize",
            scanned.unit
        );
        assert!(
            !main.contains("transport_finalize_ray("),
            "{}: transport_main still calls transport_finalize_ray",
            scanned.unit
        );
    }
}

/// The text of `02_scene_bindings.wgsl`.
const SCENE_BINDINGS_TEXT: &str =
    include_str!("../../shaders/transport_bounce/02_scene_bindings.wgsl");

/// The text of `zoning/03_zone_absorption.wgsl`.
const ZONE_ABSORPTION_TEXT: &str = include_str!("../../shaders/zoning/03_zone_absorption.wgsl");

/// The text of the absorption check kernel's piece.
const ABSORPTION_CHECK_TEXT: &str =
    include_str!("../../shaders/transport_functions/02_dispersion_absorption_uniaxial_index.wgsl");

/// Asserts, for every scanned unit, that `RayConstants` holds no array and no function takes or
/// returns it as an array holder, that no function is named `spectral_absorption`, and that no
/// function takes an array of `AbsorptionBand`. The megakernel unit declares
/// `absorption_band_term(AbsorptionBand, f32)`.
fn assert_constants_and_bands_hold_no_array(scan: &[Scanned]) {
    let mut declaring = 0usize;
    for scanned in scan {
        let unit = &scanned.unit;
        let module = scanned.module();
        for (_, ty) in module.types.iter() {
            if let TypeInner::Struct { members, .. } = &ty.inner
                && ty.name.as_deref() == Some("RayConstants")
            {
                declaring += 1;
                for member in members {
                    assert!(
                        !super::holds_array(module, member.ty),
                        "{unit}: RayConstants holds the array {:?}",
                        member.name
                    );
                }
            }
        }
        for v in scanned.violations() {
            let record = v.ty == "RayConstants";
            assert!(
                !(record && matches!(v.kind, ArrayRuleKind::Argument | ArrayRuleKind::Result)),
                "{v}"
            );
        }
        for (_, function) in module.functions.iter() {
            assert_ne!(
                function.name.as_deref(),
                Some("spectral_absorption"),
                "{unit} declares spectral_absorption"
            );
            for argument in &function.arguments {
                if let TypeInner::Array { base, .. } = &module.types[argument.ty].inner {
                    assert_ne!(
                        module.types[*base].name.as_deref(),
                        Some("AbsorptionBand"),
                        "{unit}: {:?} takes the band array {:?}",
                        function.name,
                        argument.name
                    );
                }
            }
        }
        if scanned.unit == MEGAKERNEL_UNIT {
            let (_, term) = module
                .functions
                .iter()
                .find(|(_, f)| f.name.as_deref() == Some("absorption_band_term"))
                .expect("the megakernel unit declares absorption_band_term");
            let args: Vec<String> = term
                .arguments
                .iter()
                .map(|a| super::type_name(module, a.ty))
                .collect();
            assert_eq!(args, ["AbsorptionBand", "f32"]);
        }
    }
    let hoisting = scan
        .iter()
        .filter(|s| s.declares("transport_hoist_ray_constants"))
        .count();
    assert!(
        hoisting > 0,
        "no unit declares transport_hoist_ray_constants"
    );
    assert_eq!(
        declaring, hoisting,
        "RayConstants and the hoist are declared in different units"
    );
}

/// `zoned_interior_absorption` takes array-free values, including the `RayConstants` record.
fn assert_zoned_absorption_takes_no_array(scan: &[Scanned]) {
    let units = units_declaring(scan, "zoned_interior_absorption");
    assert!(
        !units.is_empty(),
        "no unit declares zoned_interior_absorption"
    );
    for scanned in &units {
        let unit = &scanned.unit;
        let module = scanned.module();
        let (_, function) = module
            .functions
            .iter()
            .find(|(_, f)| f.name.as_deref() == Some("zoned_interior_absorption"))
            .unwrap_or_else(|| panic!("{unit}: the IR has no zoned_interior_absorption"));
        for argument in &function.arguments {
            assert!(
                !super::holds_array(module, argument.ty)
                    && !matches!(
                        module.types[argument.ty].inner,
                        TypeInner::Pointer { .. } | TypeInner::ValuePointer { .. }
                    ),
                "{unit}: zoned_interior_absorption takes {:?} of type {}",
                argument.name,
                super::type_name(module, argument.ty)
            );
        }
    }
}

/// The per-ray hoisted constants (`HOIST_N_O`, `HOIST_ALPHA_O`, `HOIST_ALPHA_E`,
/// `HOIST_ALPHA_BETA`), the segment alphas (`SEG_ALPHAS`) and the segment scattering coefficients
/// (`SEG_SIGMA_S`) are private tables. `RayConstants` keeps its scalars, no function takes the
/// alphas, the hoisted arrays or a band array, `zoned_interior_absorption` takes array-free
/// values. A build that keeps the arrays in `RayConstants` or passes `alphas` or `bands` by
/// value fails these checks. The reset of a table the hoist does not compute is `hoist_reset`'s.
#[test]
fn the_hoisted_constants_and_segment_alphas_live_in_private_tables() {
    let scan = scan_all();
    for (member, table) in [
        ("n_o_hoisted", "HOIST_N_O"),
        ("alpha_o_hoisted", "HOIST_ALPHA_O"),
        ("alpha_e_hoisted", "HOIST_ALPHA_E"),
        ("alpha_beta_hoisted", "HOIST_ALPHA_BETA"),
    ] {
        assert_moved_to_table(
            scan,
            &[member],
            &[("RayConstants", member)],
            table,
            "array<f32, 8>",
        );
    }
    assert_moved_to_table(
        scan,
        &["alphas", "alphas_interior", "sigma_s"],
        &[],
        "SEG_ALPHAS",
        "array<f32, 8>",
    );
    let text = megakernel_code(scan);
    assert!(
        text.contains("var<private> SEG_SIGMA_S: array<f32, 8> = array<f32, 8>();"),
        "the megakernel unit declares no private SEG_SIGMA_S"
    );
    assert!(
        !text.contains("SCATTER_ALPHAS"),
        "SCATTER_ALPHAS is still declared"
    );
    assert_constants_and_bands_hold_no_array(scan);
    assert_zoned_absorption_takes_no_array(scan);
}

/// How often the whitespace-free `needle` occurs in the whitespace-free `haystack`.
fn squashed_count(haystack: &str, needle: &str) -> usize {
    let squash = |s: &str| s.split_whitespace().collect::<String>();
    squash(haystack).matches(&squash(needle)).count()
}

mod hoist_reset;
mod records;

/// The band term of the WGSL `absorption_band_term`, op for op.
fn wgsl_band_term(band: &AbsorptionBand, lambda_nm: f32) -> f32 {
    match band.shape {
        BandShape::GaussianEnergy => {
            let delta_nm = band.center_nm - lambda_nm;
            let nu_diff = 1.0e7 * delta_nm / (lambda_nm * band.center_nm);
            let t = nu_diff / band.width_nm;
            band.peak * (-0.5 * t * t).exp()
        }
        BandShape::GaussianWavelength => {
            let t = (lambda_nm - band.center_nm) / band.width_nm;
            band.peak * (-0.5 * t * t).exp()
        }
    }
}

/// The band loops sum the per-band term in index order from 0.0, exactly as the CPU's
/// `spectral_absorption` does. The Rust twin of the WGSL loop (`sum = sum + term` over the bands,
/// both shapes) matches the CPU function bit for bit for eight mixed bands at sixteen wavelengths,
/// and every WGSL loop has the form the twin has: `material_absorption_*`, the three loops of
/// `zone_band_sums` and the check kernel's case loop.
#[test]
fn the_band_loops_sum_the_band_term_in_index_order_like_the_cpu() {
    let bands: Vec<AbsorptionBand> = (0..8)
        .map(|i| {
            let center = 30.0f32.mul_add(i as f32, 420.0);
            if i % 2 == 0 {
                AbsorptionBand::new(center, 18.0 + i as f32, 0.25f32.mul_add(i as f32, 0.5))
            } else {
                AbsorptionBand::energy(
                    center,
                    40.0f32.mul_add(i as f32, 900.0),
                    0.1f32.mul_add(-(i as f32), 1.5),
                )
            }
        })
        .collect();
    for step in 0..16 {
        let lambda = 20.0f32.mul_add(step as f32, 400.0);
        let mut sum = 0.0f32;
        for band in &bands {
            sum += wgsl_band_term(band, lambda);
        }
        assert_eq!(
            sum.to_bits(),
            spectral_absorption(&bands, lambda).to_bits(),
            "lambda {lambda}"
        );
    }

    let scene = code(SCENE_BINDINGS_TEXT);
    for name in [
        "material_absorption_o",
        "material_absorption_e",
        "material_absorption_beta",
    ] {
        let function = body(&scene, name);
        assert!(has(&function, "var sum: f32 = 0.0;"), "{name}");
        assert!(has(&function, "for (var i: u32 = 0u; i < min("), "{name}");
        assert!(
            has(&function, "sum = sum + absorption_band_term("),
            "{name}"
        );
    }
    let zones = body(ZONE_ABSORPTION_TEXT, "zone_band_sums");
    assert_eq!(squashed_count(&zones, "for (var i: u32 = 0u; i < min("), 3);
    for sum in ["a_o", "a_e", "a_beta"] {
        assert_eq!(
            squashed_count(&zones, &format!("{sum} = {sum} + absorption_band_term(")),
            1,
            "{sum}"
        );
    }
    let check = body(ABSORPTION_CHECK_TEXT, "absorption_main");
    assert!(has(
        &check,
        "for (var i: u32 = 0u; i < min(band_count, 8u);"
    ));
    assert!(has(&check, "sum = sum + absorption_band_term("));
}
