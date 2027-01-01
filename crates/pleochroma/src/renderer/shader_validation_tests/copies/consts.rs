//! The module-scope scalar constants that exist in more than one WGSL file (the cone
//! cosines, the ASET zone bands, the sun disc, the stream salts, the CIE grid, the exp
//! polynomial) agree across every copy, and equal the Rust constants they mirror.
//!
//! The function pin in the parent compares signatures and bodies; a constant is not part of
//! any function, so it is compared here. The population is the one of the function pin; a
//! `wt_` prefix (the Ray-Traced kernel's renaming) is dropped from a name.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    ENVIRONMENT_WGSL_ENTRY, STANDALONE_CHECK_SOURCES, TRANSPORT_BOUNCE_PIECE_SOURCES,
    TRANSPORT_FUNCTIONS_PIECE_SOURCES, TRANSPORT_PHYSICS_PIECE_SOURCES, WHITTED_PIECE_SOURCES,
    strip_line_comments,
};

/// One `const NAME: f32|u32|i32 = VALUE;` at the start of a line of a WGSL file.
#[derive(Clone, Debug)]
struct ConstDef {
    name: String,
    label: &'static str,
    ty: String,
    value: String,
}

/// The value of an integer literal (`8u`, `0xA511E9B3u`, `1i`).
fn parse_integer(value: &str) -> Option<u64> {
    let text: String = value.split_whitespace().collect();
    let digits = text.trim_end_matches(['u', 'i']);
    digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
        .map_or_else(
            || digits.parse().ok(),
            |hex| u64::from_str_radix(hex, 16).ok(),
        )
}

/// The comparison key of an f32 value: its bits.
fn f32_key(value: f32) -> String {
    format!("f32 {:#010x}", value.to_bits())
}

impl ConstDef {
    /// The value a definition stands for: the f32 bits of a float literal, the number of an
    /// integer literal (so `0xa24baed4u` and `0xA24BAED4u` agree), else the text without
    /// whitespace (an expression such as `(400.0 / 8.0) / 106.85547`). The type is part of it.
    fn key(&self) -> String {
        let text: String = self.value.split_whitespace().collect();
        let parsed = if self.ty == "f32" {
            text.parse::<f32>().ok().map(f32_key)
        } else {
            parse_integer(&text).map(|number| format!("{} {number}", self.ty))
        };
        parsed.unwrap_or_else(|| format!("{} {text}", self.ty))
    }
}

/// Every scalar module-scope constant of `src` (comments removed).
fn scalar_consts(label: &'static str, src: &str) -> Vec<ConstDef> {
    strip_line_comments(src)
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("const ")?;
            let (name, rest) = rest.split_once(':')?;
            let (ty, value) = rest.split_once('=')?;
            let ty = ty.trim();
            if !matches!(ty, "f32" | "u32" | "i32") {
                return None;
            }
            let value = value.trim_end().strip_suffix(';')?.trim();
            Some(ConstDef {
                name: name.trim().trim_start_matches("wt_").to_string(),
                label,
                ty: ty.to_string(),
                value: value.to_string(),
            })
        })
        .collect()
}

/// The scalar constants of every WGSL source of the function pin's population.
fn all_const_definitions() -> Vec<ConstDef> {
    let mut all = Vec::new();
    for &(label, src) in TRANSPORT_PHYSICS_PIECE_SOURCES
        .iter()
        .chain(TRANSPORT_BOUNCE_PIECE_SOURCES)
        .chain(TRANSPORT_FUNCTIONS_PIECE_SOURCES)
        .chain(std::iter::once(&ENVIRONMENT_WGSL_ENTRY))
        .chain(WHITTED_PIECE_SOURCES)
        .chain(STANDALONE_CHECK_SOURCES)
    {
        all.extend(scalar_consts(label, src));
    }
    all
}

/// Every definition of the constant `name`, in every source.
fn definitions(name: &str) -> Vec<ConstDef> {
    all_const_definitions()
        .into_iter()
        .filter(|def| def.name == name)
        .collect()
}

/// The names defined more than once.
fn duplicated_names(defs: &[ConstDef]) -> BTreeSet<&str> {
    let mut seen = BTreeSet::new();
    let mut duplicated = BTreeSet::new();
    for def in defs {
        if !seen.insert(def.name.as_str()) {
            duplicated.insert(def.name.as_str());
        }
    }
    duplicated
}

/// One message per later definition whose value differs from the first definition of its name.
fn disagreements(defs: &[ConstDef]) -> Vec<String> {
    let mut by_name: BTreeMap<&str, Vec<&ConstDef>> = BTreeMap::new();
    for def in defs {
        by_name.entry(def.name.as_str()).or_default().push(def);
    }
    let mut out = Vec::new();
    for (name, copies) in &by_name {
        let first = copies[0];
        for other in &copies[1..] {
            if other.key() != first.key() {
                out.push(format!(
                    "`{name}` is `{}` in {} but `{}` in {}",
                    first.value, first.label, other.value, other.label
                ));
            }
        }
    }
    out
}

/// Every scalar constant defined in more than one WGSL file has one value everywhere (the
/// cone cosines, `ASET_*`, the sun disc, the salts, the CIE grid, `PI`, `EXP_*`, ...).
#[test]
fn same_named_scalar_constants_agree_everywhere_they_are_defined() {
    let defs = all_const_definitions();
    let duplicated = duplicated_names(&defs);
    for name in [
        "TENT_KEY_OUTER_COS",
        "CARD_INNER_COS",
        "ASET_SIGMA_NM",
        "ASET_EDGE_75_HI",
        "SUN_DISC_COS",
        "SUN_RADIANCE",
        "RING_LIGHT_COUNT",
        "PI",
        "EXP_LOG2E",
        "NUM_CHANNELS",
        "FROSTED_DIR_U_STREAM",
        "CIE_15_2004_CMF_END_NM",
    ] {
        assert!(
            duplicated.contains(name),
            "`{name}` is no longer found in two sources: the scan matched nothing"
        );
    }
    assert!(duplicated.len() >= 25, "only {} names", duplicated.len());
    assert_eq!(disagreements(&defs), [] as [String; 0]);
}

/// A duplicate that differs fails the comparison, whatever the spelling of the same value.
#[test]
fn a_scalar_constant_copy_with_another_value_is_a_disagreement() {
    let def = |label, name: &str, ty: &str, value: &str| ConstDef {
        name: name.to_string(),
        label,
        ty: ty.to_string(),
        value: value.to_string(),
    };
    let same = [
        def("a", "SALT", "u32", "0xa511e9b3u"),
        def("b", "SALT", "u32", "0xA511E9B3u"),
        def("a", "COS", "f32", "0.50"),
        def("b", "COS", "f32", "0.5"),
        def("a", "COUNT", "u32", "16u"),
        def("b", "COUNT", "u32", "0x10u"),
    ];
    assert_eq!(disagreements(&same), [] as [String; 0]);
    assert_eq!(duplicated_names(&same).len(), 3);
    for (first, second, ty) in [
        ("0xA511E9B3u", "0xA511E9B4u", "u32"),
        ("0.9999889", "0.9999888", "f32"),
        ("16u", "17u", "u32"),
        (
            "(400.0 / 8.0) / 106.85547",
            "(400.0 / 8.0) / 106.8555",
            "f32",
        ),
    ] {
        let differing = [def("a", "X", ty, first), def("b", "X", ty, second)];
        assert_eq!(disagreements(&differing).len(), 1, "{first} vs {second}");
    }
}

/// The cone cosines, the ASET bands and the sun disc of every WGSL copy equal the Rust
/// constants of `optics::raytracer::environment`, bit for bit.
#[test]
fn the_shader_lighting_constants_equal_the_rust_ones() {
    use crate::optics::raytracer::environment::{rig, sun};
    let floats: &[(&str, f32)] = &[
        ("TENT_KEY_OUTER_COS", rig::TENT_KEY_OUTER_COS),
        ("TENT_KEY_INNER_COS", rig::TENT_KEY_INNER_COS),
        ("SPARK_OUTER_COS", rig::SPARK_OUTER_COS),
        ("SPARK_INNER_COS", rig::SPARK_INNER_COS),
        ("CARD_OUTER_COS", rig::CARD_OUTER_COS),
        ("CARD_INNER_COS", rig::CARD_INNER_COS),
        ("ASET_RED_NM", rig::ASET_RED_NM),
        ("ASET_GREEN_NM", rig::ASET_GREEN_NM),
        ("ASET_BLUE_NM", rig::ASET_BLUE_NM),
        ("ASET_SIGMA_NM", rig::ASET_SIGMA_NM),
        ("ASET_RED_GAIN", rig::ASET_RED_GAIN),
        ("ASET_GREEN_GAIN", rig::ASET_GREEN_GAIN),
        ("ASET_BLUE_GAIN", rig::ASET_BLUE_GAIN),
        ("ASET_EDGE_45_LO", rig::ASET_EDGE_45_LO),
        ("ASET_EDGE_45_HI", rig::ASET_EDGE_45_HI),
        ("ASET_EDGE_75_LO", rig::ASET_EDGE_75_LO),
        ("ASET_EDGE_75_HI", rig::ASET_EDGE_75_HI),
        ("SUN_DISC_COS", sun::SUN_DISC_COS),
        ("SUN_ONE_MINUS_COS", sun::SUN_ONE_MINUS_COS),
        ("SUN_SOLID_ANGLE", sun::SUN_SOLID_ANGLE),
        ("SUN_RADIANCE", sun::SUN_RADIANCE),
    ];
    for &(name, rust) in floats {
        let copies = definitions(name);
        assert!(
            copies.len() >= 2,
            "`{name}` is defined in {} files",
            copies.len()
        );
        for def in copies {
            assert_eq!(
                def.key(),
                f32_key(rust),
                "{name} in {}: `{}` differs from the Rust value {rust:e}",
                def.label,
                def.value
            );
        }
    }
    let ring = definitions("RING_LIGHT_COUNT");
    assert!(ring.len() >= 2);
    for def in ring {
        assert_eq!(
            parse_integer(&def.value),
            u64::try_from(crate::optics::studio_rig::RING_LIGHT_COUNT).ok(),
            "RING_LIGHT_COUNT in {}",
            def.label
        );
    }
}

/// Every definition of a stream salt or flag bit, in the megakernel pieces and in the
/// standalone check shaders alike, equals the CPU constant. (`wgsl_u32_const` of the constants
/// tests reads the first definition of a name only.)
#[test]
fn every_definition_of_a_stream_salt_equals_the_cpu_constant() {
    use crate::{
        optics::raytracer::sampling::{
            BIREFRINGENT_SPLIT_STREAM, DISTANCE_SAMPLE_STREAM, FRESNEL_BRANCH_STREAM,
            FROSTED_DIR_U_STREAM, FROSTED_DIR_V_STREAM, FROSTED_NEE_ENV_DIR_U_STREAM,
            FROSTED_NEE_ENV_DIR_V_STREAM, HERO_WAVELENGTH_ROTATION_STREAM, MODE_COUPLING_STREAM,
            NEE_ENV_DIR_U_STREAM, NEE_ENV_DIR_V_STREAM, PHASE_DIR_U_STREAM, PHASE_DIR_V_STREAM,
            PIXEL_JITTER_X_ROTATION_STREAM, PIXEL_JITTER_Y_ROTATION_STREAM,
            RUSSIAN_ROULETTE_STREAM,
        },
        renderer::buffers::GpuTransportParams,
    };
    let cases: &[(&str, u32)] = &[
        ("DISTANCE_SAMPLE_STREAM", DISTANCE_SAMPLE_STREAM),
        ("PHASE_DIR_U_STREAM", PHASE_DIR_U_STREAM),
        ("PHASE_DIR_V_STREAM", PHASE_DIR_V_STREAM),
        ("NEE_ENV_DIR_U_STREAM", NEE_ENV_DIR_U_STREAM),
        ("NEE_ENV_DIR_V_STREAM", NEE_ENV_DIR_V_STREAM),
        ("FROSTED_NEE_ENV_DIR_U_STREAM", FROSTED_NEE_ENV_DIR_U_STREAM),
        ("FROSTED_NEE_ENV_DIR_V_STREAM", FROSTED_NEE_ENV_DIR_V_STREAM),
        ("FRESNEL_BRANCH_STREAM", FRESNEL_BRANCH_STREAM),
        ("BIREFRINGENT_SPLIT_STREAM", BIREFRINGENT_SPLIT_STREAM),
        ("MODE_COUPLING_STREAM", MODE_COUPLING_STREAM),
        ("RUSSIAN_ROULETTE_STREAM", RUSSIAN_ROULETTE_STREAM),
        ("FROSTED_DIR_U_STREAM", FROSTED_DIR_U_STREAM),
        ("FROSTED_DIR_V_STREAM", FROSTED_DIR_V_STREAM),
        (
            "PIXEL_JITTER_X_ROTATION_STREAM",
            PIXEL_JITTER_X_ROTATION_STREAM,
        ),
        (
            "PIXEL_JITTER_Y_ROTATION_STREAM",
            PIXEL_JITTER_Y_ROTATION_STREAM,
        ),
        (
            "HERO_WAVELENGTH_ROTATION_STREAM",
            HERO_WAVELENGTH_ROTATION_STREAM,
        ),
        ("PARAMS_COLLECT_BIT", GpuTransportParams::COLLECT_BIT),
    ];
    let mut copies_checked = 0_usize;
    for &(name, cpu_value) in cases {
        let found = definitions(name);
        assert!(!found.is_empty(), "{name}: no WGSL definition");
        for def in found {
            assert_eq!(
                parse_integer(&def.value),
                Some(u64::from(cpu_value)),
                "{name} in {}: `{}` differs from the CPU value 0x{cpu_value:08x}",
                def.label,
                def.value
            );
            copies_checked += 1;
        }
    }
    // The six salts of `rng_equivalence.wgsl` are copies on top of the megakernel's own.
    assert!(copies_checked >= cases.len() + 6, "{copies_checked} copies");
}
