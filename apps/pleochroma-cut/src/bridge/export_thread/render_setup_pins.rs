//! Identity pins for the render-setup helpers shared with the browser app through
//! `pleochroma::render_setup`: the resolved `GemMaterial` for several materials x
//! override combinations, the ICC profile bytes per `ColorSpace`, the PNG bytes
//! [`save_png`] writes for a fixed RGBA buffer, `hash_planes` for fixed plane sets, the
//! frosted-girdle classification and stone-width measurement for fixed designs, the
//! `Backdrop` settings representation, and the sample-count slider mapping.
//!
//! The pinned values are read through the desktop's own paths, which re-export the helpers;
//! the ICC profile comes from `pleochroma` directly.
//! Hashes are 64-bit FNV-1a over a stable byte form (the raw bytes, or the `Debug` dump for
//! a struct), so they do not depend on `std`'s hasher.

use super::tonemap_png::save_png;
use crate::{
    bridge::{
        frame_cache::{girdle_finish::GirdleFinishCache, stone_width::StoneWidthCache},
        render_thread::{MaterialOverrides, RenderContext, apply_material_overrides, hash_planes},
    },
    gui::render::sample_scale,
    settings::model::Backdrop,
};
use glam::Vec3;
use pleochroma::render_setup::{find_material, icc_profile};
use pleochroma::{
    color::ColorSpace,
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
    optics::materials::GemMaterial,
};
use std::fmt::Write as _;

const SPACES: [ColorSpace; 4] = [
    ColorSpace::Srgb,
    ColorSpace::DisplayP3,
    ColorSpace::Rec2020,
    ColorSpace::AcesCg,
];

fn fnv1a(bytes: &[u8]) -> u64 {
    pleochroma_solid::mesh_cache::fnv1a_64(bytes.iter().copied())
}

fn override_combos() -> [MaterialOverrides; 6] {
    let off = MaterialOverrides {
        inclusion_sigma_s: 0.0,
        c_axis_override: None,
        alpha_axis_override: None,
        edge_rounding_radius: 0.0,
        stone_width_mm: 0.0,
    };
    let axis = Vec3::new(0.3, 0.4, 0.866).normalize();
    [
        off,
        MaterialOverrides {
            inclusion_sigma_s: 0.35,
            ..off
        },
        MaterialOverrides {
            c_axis_override: Some(axis),
            ..off
        },
        MaterialOverrides {
            edge_rounding_radius: 0.02,
            ..off
        },
        MaterialOverrides {
            stone_width_mm: 6.5,
            ..off
        },
        MaterialOverrides {
            inclusion_sigma_s: 0.35,
            c_axis_override: Some(axis),
            alpha_axis_override: None,
            edge_rounding_radius: 0.02,
            stone_width_mm: 6.5,
        },
    ]
}

/// One `Debug` dump per (material name x override combo), hashed per combo.
fn material_dump_hashes() -> Vec<u64> {
    let mut custom = GemMaterial::emerald();
    custom.name = "Custom Green".to_string();
    let customs = vec![custom];
    let mut forced = GemMaterial::sapphire();
    forced.name = "Editor Override".to_string();
    let planes = StandardGemCuts::standard_round_brilliant();

    override_combos()
        .iter()
        .map(|overrides| {
            let mut dump = String::new();
            for name in [
                "Diamond",
                "sapphire",
                "Emerald",
                "custom green",
                "no such stone",
            ] {
                // `find_material` returns `None` for an unknown name instead of
                // substituting a material. The refusal is pinned as a marker, not a dump.
                match find_material(&customs, name).cloned() {
                    Some(base) => {
                        let applied = apply_material_overrides(
                            base,
                            overrides,
                            &planes,
                            &mut StoneWidthCache::new(),
                        );
                        let _ = writeln!(dump, "{applied:?}");
                    }
                    None => dump.push_str("<unresolved>\n"),
                }
            }
            let context = RenderContext {
                material_name: "Diamond".to_owned(),
                material_override: Some(forced.clone()),
                ..RenderContext::default()
            };
            let base = context.base_material().expect("forced override").clone();
            let applied =
                apply_material_overrides(base, overrides, &planes, &mut StoneWidthCache::new());
            let _ = writeln!(dump, "{applied:?}");
            fnv1a(without_zoning_field(&dump).as_bytes())
        })
        .collect()
}

/// The dump with the `None` `zoning` and `alpha_axis` fields projected out.
///
/// `GemMaterial`'s `zoning` is its last field, so an unzoned material prints a trailing
/// `, zoning: None`. Removing exactly that text keeps the pinned bytes. A material with
/// zones or a second axis prints `Some(..)`, is left alone, and fails the pin.
fn without_zoning_field(dump: &str) -> std::borrow::Cow<'_, str> {
    std::borrow::Cow::Owned(
        dump.replace(", zoning: None", "")
            .replace(", alpha_axis: None", ""),
    )
}

/// The hashes of [`material_dump_hashes`] (through [`without_zoning_field`]).
const MATERIAL_DUMP_HASHES: [u64; 6] = [
    13_469_917_446_129_146_836,
    10_012_401_426_800_903_076,
    941_831_393_550_891_786,
    17_974_789_559_214_502_180,
    2_197_495_405_388_752_559,
    2_679_305_372_847_010_057,
];

#[test]
fn resolved_material_dumps_are_pinned() {
    // The pin tracks every `GemMaterial` `Debug` dump, so it moves when a material's fields,
    // its default values or the model-unit scale (`MODEL_UNIT_FACE_UP_PATH`) change. It guards
    // the desktop's re-export paths, not upstream material physics.
    assert_eq!(material_dump_hashes(), MATERIAL_DUMP_HASHES);
}

#[test]
fn icc_profile_bytes_are_pinned() {
    let got: Vec<(usize, u64)> = SPACES
        .iter()
        .map(|&space| {
            let bytes = icc_profile::build(space);
            (bytes.len(), fnv1a(&bytes))
        })
        .collect();
    // The profile's copyright text names the crate and its description is the color space's
    // label, so a change of either changes these bytes.
    assert_eq!(
        got,
        [
            (2580, 6_563_937_239_482_988_125),
            (2588, 4_153_491_096_910_666_361),
            (2584, 16_311_898_375_820_874_990),
            (2584, 12_113_861_983_055_148_996),
        ]
    );
}

#[test]
fn save_png_bytes_are_pinned() {
    let (width, height) = (7u32, 5u32);
    let rgba: Vec<u8> = (0..width * height * 4)
        .map(|i| (i * 37 + 11).to_le_bytes()[0])
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let got: Vec<(usize, u64)> = SPACES
        .iter()
        .map(|&space| {
            let path = dir.path().join(format!("{space:?}.png"));
            save_png(&path, width, height, &rgba, space).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            (bytes.len(), fnv1a(&bytes))
        })
        .collect();
    assert_eq!(
        got,
        [
            // The sRGB file embeds no profile; the others carry the crate name, as above.
            (213, 10_826_987_011_992_901_810),
            (2598, 6_763_436_604_264_667_206),
            (2612, 5_642_398_510_924_865_844),
            (2617, 12_985_920_966_433_960_175),
        ]
    );
}

fn fixed_plane_sets() -> [Vec<GpuFacetPlane>; 3] {
    [
        StandardGemCuts::standard_round_brilliant(),
        StandardGemCuts::emerald_cut(),
        Vec::new(),
    ]
}

#[test]
fn hash_planes_outputs_are_pinned() {
    let got: Vec<u64> = fixed_plane_sets().iter().map(|p| hash_planes(p)).collect();
    assert_eq!(
        got,
        [
            9_156_382_085_212_162_079,
            12_772_034_658_704_493_466,
            8_556_445_246_977_061_536,
        ]
    );
}

#[test]
fn girdle_finish_and_stone_width_outputs_are_pinned() {
    let designs = [
        StandardGemCuts::standard_round_brilliant(),
        StandardGemCuts::emerald_cut(),
    ];
    let mut girdle = GirdleFinishCache::new();
    let mut width = StoneWidthCache::new();
    let got: Vec<(usize, u64, Option<u64>)> = designs
        .iter()
        .map(|planes| {
            let finishes = girdle.ensure(planes);
            let finish_hash = fnv1a(format!("{finishes:?}").as_bytes());
            (
                finishes.len(),
                finish_hash,
                width.ensure(planes).map(f64::to_bits),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (
                74,
                13_475_232_019_886_019_249,
                // The core's pinned brilliant `width_caliper` (0x3fff_ffff_e989_4f9c in the
                // `stone_metrics` measure tests): 2 - 8.4e-8, inside the f32 plane rounding.
                // SOLID_EXTENTS_VERSION 6: the figure is the core pin's brilliant one, two ulps from
                // the core pin's value (StoneWidthCache::ensure runs the core measure).
                Some(4_611_686_018_050_510_748)
            ),
            (
                34,
                13_461_213_193_500_309_065,
                Some(4_609_884_578_683_813_888)
            ),
        ]
    );
}

/// Pins the albedo of each backdrop choice, the pill indices (Black is 3), the index
/// fallback and default (White), and the on-disk TOML names. The tray radiance follows the
/// lighting, so it is not pinned here. Saved settings always write the name.
#[test]
fn backdrop_albedos_indices_default_and_settings_form_are_pinned() {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Wrapper {
        backdrop: Backdrop,
    }
    let all = [
        Backdrop::AsLit,
        Backdrop::Grey,
        Backdrop::White,
        Backdrop::Black,
    ];
    let albedo_bits: Vec<u32> = all
        .into_iter()
        .map(|b| {
            pleochroma::render_setup::Backdrop::from_index(b.index())
                .albedo()
                .to_bits()
        })
        .collect();
    assert_eq!(
        albedo_bits,
        [
            0.0_f32.to_bits(),
            0.18_f32.to_bits(),
            0.90_f32.to_bits(),
            0.02_f32.to_bits()
        ]
    );
    let indices: Vec<i32> = all.into_iter().map(Backdrop::index).collect();
    assert_eq!(indices, [0, 1, 2, 3]);
    for index in -1..5 {
        let back = Backdrop::from_index(index);
        assert_eq!(
            back.index(),
            if (0..=3).contains(&index) { index } else { 2 }
        );
    }
    assert_eq!(Backdrop::default(), Backdrop::White);
    // As Lit resolves to exactly 0.0 under every preset (the preset's own ground).
    assert_eq!(
        Backdrop::AsLit
            .resolve(
                pleochroma::optics::raytracer::LightingPreset::default(),
                0.8,
                1.2
            )
            .to_bits(),
        0.0_f32.to_bits()
    );
    for backdrop in all {
        let text = toml::to_string(&Wrapper { backdrop }).unwrap();
        assert_eq!(text, format!("backdrop = \"{backdrop:?}\"\n"));
        let back: Wrapper = toml::from_str(&text).unwrap();
        assert_eq!(back, Wrapper { backdrop });
    }
}

/// Black, Grey and White are trays of rising albedo, so a lighter backdrop is a brighter tray
/// under every light; As Lit adds none. The values themselves follow the tray model.
#[test]
fn a_lighter_backdrop_is_a_brighter_tray_under_every_light() {
    use pleochroma::optics::raytracer::LightingPreset;
    for (preset, yaw, pitch) in [
        (LightingPreset::WhiteTray, 0.85, 0.95),
        (LightingPreset::IsoHemisphere, 0.85, 0.95),
        (
            LightingPreset::default(),
            48.0_f32.to_radians(),
            72.0_f32.to_radians(),
        ),
    ] {
        let [as_lit, black, gray, white] = [
            Backdrop::AsLit,
            Backdrop::Black,
            Backdrop::Grey,
            Backdrop::White,
        ]
        .map(|backdrop| backdrop.resolve(preset, yaw, pitch));
        assert_eq!(as_lit.to_bits(), 0.0_f32.to_bits(), "{preset:?}");
        assert!(
            0.0 < black && black < gray && gray < white && white.is_finite(),
            "{preset:?}: {black} {gray} {white}"
        );
    }
}

#[test]
fn sample_scale_mapping_is_pinned() {
    let counts: Vec<u32> = (0..16).map(sample_scale::exponent_to_count).collect();
    assert_eq!(
        counts,
        [
            8, 8, 8, 8, 16, 32, 64, 128, 256, 512, 1024, 1024, 1024, 1024, 1024, 1024
        ]
    );
    let exps: Vec<u32> = [0, 1, 8, 9, 300, 511, 512, 1024, 4096, u32::MAX]
        .into_iter()
        .map(sample_scale::count_to_exponent)
        .collect();
    assert_eq!(exps, [3, 3, 3, 3, 8, 8, 9, 10, 10, 10]);
    assert_eq!(sample_scale::exponent_to_count_bounded(9, 7, 13), 512);
    assert_eq!(sample_scale::count_to_exponent_bounded(100_000, 7, 13), 13);
    assert_eq!(
        (sample_scale::MIN_EXPONENT, sample_scale::MAX_EXPONENT),
        (3, 10)
    );
}
