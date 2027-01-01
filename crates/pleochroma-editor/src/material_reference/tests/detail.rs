//! Tests of the details model: chart paths, series counts, colors, variants, effects and weight.

use pleochroma::{
    color::{
        body_color::{Illuminant, body_colors},
        principal_axes::{PrincipalFrame, face_up_body_color},
    },
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        dispersion::DispersionModel,
        inclusions::catalogue::presets_for,
        materials::{
            AbsorptionUnit, GemMaterial, MaterialLook, MaterialProblem, OpticalCharacter,
            variants::{
                ColorVariant, MATERIAL_DEFAULT_REFERENCE_PATH_MM, VariantProvenance,
                built_in_variants, face_up_swatch, face_up_swatch_path,
            },
        },
    },
};
use pleochroma_cut_core::{
    critical_angle_deg,
    material::{BuiltinMaterials, pattern::typical_patterns},
};

use crate::{
    material_lookup::EditorMaterialLookup,
    material_reference::{
        DetailContext, DetailProblem, MaterialDetail,
        curves::{
            FittedCurve, LINE_D_NM, index_curve_path_fitted, index_samples_path, index_ticks,
            shared_index_range, spectrum_path, x_of_wavelength,
        },
        detail::{BandRow, DetailRow, material_detail_for_variant},
        index_curve_path, material_detail,
        text::NONE_TEXT,
        weight_of,
    },
};

fn detail(name: &str) -> MaterialDetail {
    material_detail(name, &BuiltinMaterials, &DetailContext::default())
        .unwrap_or_else(|_| panic!("{name} has a details page"))
}

/// The `(x, y)` points of an `M x y L x y ...` path.
fn points(path: &str) -> Vec<(f32, f32)> {
    let tokens: Vec<&str> = path.split_whitespace().collect();
    tokens
        .chunks(3)
        .map(|c| (c[1].parse().expect("x"), c[2].parse().expect("y")))
        .collect()
}

#[test]
fn index_paths_stay_inside_the_viewbox_and_fall_with_wavelength() {
    for material in GemMaterial::built_in() {
        let d = detail(&material.name);
        for series in &d.ri.series {
            let pts = points(&series.path);
            assert_eq!(pts.len(), 81, "{}", material.name);
            for (x, y) in &pts {
                assert!((0.0..=100.0).contains(x), "{} x {x}", material.name);
                assert!((0.0..=100.0).contains(y), "{} y {y}", material.name);
            }
            // The index falls toward red, so y (downward) never decreases.
            for pair in pts.windows(2) {
                assert!(
                    pair[1].1 >= pair[0].1 - 0.006,
                    "{} {}: the curve rises with wavelength",
                    material.name,
                    series.label
                );
            }
        }
    }
}

#[test]
fn shared_index_path_matches_the_editor_sparkline_rule() {
    let model = GemMaterial::by_name("Sapphire")
        .expect("Sapphire")
        .dispersion;
    let FittedCurve { path, top, bottom } = index_curve_path_fitted(&model);
    assert_eq!(path, index_curve_path(&model, bottom, top));
    assert!(top > bottom);
    let samples: Vec<f32> = (0_i16..=80)
        .map(|s| model.evaluate(f32::from(s).mul_add(5.0, DispersionModel::BAND_MIN_NM)))
        .collect();
    assert_eq!((bottom, top), shared_index_range(&[samples]));
}

#[test]
fn series_count_follows_the_optic_character() {
    for material in GemMaterial::built_in() {
        let d = detail(&material.name);
        let expected = if material.biaxial_delta_beta_alpha.is_some() {
            3
        } else {
            match material.optical_character {
                OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative => 2,
                _ => 1,
            }
        };
        assert_eq!(d.ri.series.len(), expected, "{}", material.name);
    }
    assert_eq!(detail("Diamond").ri.series.len(), 1);
    assert_eq!(detail("Sapphire").ri.series.len(), 2);
    assert_eq!(detail("Alexandrite").ri.series.len(), 3);
    assert_eq!(detail("Alexandrite").ri.guides.len(), 5);
}

#[test]
fn colors_equal_the_apps_own_color_code() {
    for material in GemMaterial::built_in() {
        let d = detail(&material.name);
        let face_up = d.colors.rows.last().expect("face-up row");
        assert!(face_up.face_up);
        let expected = face_up_swatch(
            &material.absorption,
            material.absorption_unit,
            7.0,
            material,
        );
        assert_eq!(face_up.daylight.srgb, expected.srgb, "{}", material.name);
        assert_eq!(d.header.swatch_daylight, expected.srgb, "{}", material.name);

        let path = face_up_swatch_path(material.absorption_unit, 7.0);
        let frame = material
            .absorption
            .is_pleochroic
            .then(|| PrincipalFrame::of_material(material));
        let lamp = face_up_body_color(
            &material.absorption,
            frame.as_ref(),
            path,
            Illuminant::Planckian(3200.0),
        );
        assert_eq!(face_up.incandescent.srgb, lamp.srgb, "{}", material.name);
        assert_eq!(d.header.swatch_incandescent, lamp.srgb, "{}", material.name);
    }
    // Per-direction rows are `body_colors`.
    let alexandrite = GemMaterial::by_name("Alexandrite").expect("Alexandrite");
    let path = face_up_swatch_path(alexandrite.absorption_unit, 7.0);
    let day = body_colors(&alexandrite.absorption, path, Illuminant::D65);
    let lamp = body_colors(&alexandrite.absorption, path, Illuminant::Planckian(3200.0));
    let rows = detail("Alexandrite").colors.rows;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].daylight.srgb, day.o_ray.srgb);
    assert_eq!(rows[1].daylight.srgb, day.beta_ray.expect("beta").srgb);
    assert_eq!(rows[2].daylight.srgb, day.e_ray.srgb);
    assert_eq!(rows[1].incandescent.srgb, lamp.beta_ray.expect("beta").srgb);
    assert_eq!(rows[0].label, "\u{3b1} along c");
    assert_eq!(rows[1].label, "\u{3b2} along a");
    assert_eq!(rows[2].label, "\u{3b3} along b");
}

#[test]
fn spectrum_series_follow_the_tensor() {
    assert_eq!(detail("Alexandrite").spectrum.series.len(), 3);
    assert_eq!(detail("Sapphire").spectrum.series.len(), 2);
    let diamond = detail("Diamond");
    assert_eq!(diamond.spectrum.series.len(), 1);
    assert_eq!(diamond.spectrum.series[0].bands, [] as [BandRow; 0]);
    let alexandrite = detail("Alexandrite");
    for series in &alexandrite.spectrum.series {
        let peaks: Vec<f32> = series.bands.iter().map(|b| b.peak).collect();
        assert!(peaks.windows(2).all(|w| w[0] >= w[1]), "sorted by peak");
        for path in [&series.absorption_path, &series.transmission_path] {
            assert!(points(path).iter().all(|(_, y)| (0.0..=100.0).contains(y)));
        }
    }
}

/// The transmission path of a colorless material runs along the top edge at y = 0.00.
#[test]
fn a_colorless_stone_transmits_everything() {
    let diamond = detail("Diamond");
    let transmitted = points(&diamond.spectrum.series[0].transmission_path);
    assert_eq!(transmitted.len(), 201);
    for (_, y) in transmitted {
        assert_eq!(y, 0.0, "Diamond transmits all light, so y is 0.00");
    }
}

/// A band absorbs light, so transmission is lowest (y is largest) at the strongest band, and
/// higher again at the far red end.
#[test]
fn transmission_is_lowest_at_the_strongest_band() {
    let ruby = detail("Ruby");
    assert_eq!(ruby.spectrum.series.len(), 2);
    for series in &ruby.spectrum.series {
        let strongest = series
            .bands
            .iter()
            .max_by(|a, b| a.peak.total_cmp(&b.peak))
            .expect("Ruby has absorption bands");
        let target_x = x_of_wavelength(strongest.center_nm);
        let transmitted = points(&series.transmission_path);
        let at_band = transmitted
            .iter()
            .copied()
            .min_by(|a, b| (a.0 - target_x).abs().total_cmp(&(b.0 - target_x).abs()))
            .expect("a transmission path");
        let largest_y = transmitted
            .iter()
            .map(|(_, y)| *y)
            .fold(f32::NEG_INFINITY, f32::max);
        assert_eq!(
            at_band.1, largest_y,
            "{}: lowest transmission at the strongest band ({:.1} nm)",
            series.label, strongest.center_nm
        );
        let far_red = transmitted
            .iter()
            .find(|(x, _)| (*x - 100.0).abs() < 0.01)
            .expect("the path ends at the red end");
        assert!(
            far_red.1 < at_band.1,
            "{}: Ruby transmits more at the far red end ({}) than at the band ({})",
            series.label,
            far_red.1,
            at_band.1
        );
    }
}

/// The index gridlines land on round steps inside the plot and descend as the index rises; with
/// no round step fitting, the two edge ticks mark the top and bottom of the plot.
#[test]
fn index_ticks_sit_on_round_steps_inside_the_plot() {
    let ticks = index_ticks(1.76, 1.77);
    assert!((2..=4).contains(&ticks.len()), "{} ticks", ticks.len());
    let value_of = |tick_index: usize| -> f64 {
        ticks[tick_index]
            .text
            .parse::<f64>()
            .expect("a numeric tick label")
    };
    let on_step = |value: f64, step: f64| ((value / step) - (value / step).round()).abs() < 1e-9;
    for tick in &ticks {
        let value: f64 = tick.text.parse().expect("a numeric tick label");
        assert!((1.760..=1.770).contains(&value), "{}", tick.text);
        assert!(
            on_step(value, 0.002) || on_step(value, 0.005),
            "{}",
            tick.text
        );
        assert!(
            (0.0..=100.0).contains(&tick.position),
            "{} at {}",
            tick.text,
            tick.position
        );
    }
    for pair in 0..ticks.len() - 1 {
        assert!(value_of(pair) < value_of(pair + 1));
        assert!(
            ticks[pair].position > ticks[pair + 1].position,
            "positions fall as the values rise"
        );
    }
    let edges = index_ticks(1.76, 1.7605);
    assert_eq!(edges.len(), 2);
    assert_eq!(edges[0].position, 0.0);
    assert_eq!(edges[1].position, 100.0);
}
#[test]
fn variants_equal_the_built_in_list_and_effects_equal_the_catalogues() {
    for material in GemMaterial::built_in() {
        let d = detail(&material.name);
        let keys: Vec<String> = built_in_variants(&material.name)
            .into_iter()
            .map(|v| v.key)
            .collect();
        let shown: Vec<String> = d.variants.iter().map(|v| v.key.clone()).collect();
        assert_eq!(shown, keys, "{}", material.name);
        assert!(d.variants[0].selected);

        let presets: Vec<String> = presets_for(&material.name)
            .iter()
            .map(|p| p.name.to_owned())
            .collect();
        assert_eq!(d.effects.inclusion_presets, presets, "{}", material.name);
        let look = MaterialLook::of(&material.name);
        assert_eq!(d.effects.structure.is_some(), look.structure.is_some());
        assert_eq!(d.effects.sheen.as_deref(), look.inclusion_preset);
        assert_eq!(d.effects.haze_body.is_some(), look.haze_sigma_s.is_some());
        let zoning: Vec<&str> = typical_patterns(&material.name)
            .iter()
            .map(|p| p.label)
            .collect();
        assert_eq!(d.effects.typical_zoning, zoning, "{}", material.name);
    }
}

#[test]
fn selecting_a_variant_replaces_the_spectrum() {
    let variants = built_in_variants("Sapphire");
    assert!(variants.len() > 1);
    let key = &variants[1].key;
    let d = material_detail_for_variant(
        "Sapphire",
        &BuiltinMaterials,
        &DetailContext::default(),
        key,
    )
    .expect("detail");
    assert!(d.variants.iter().any(|v| v.selected && &v.key == key));
    assert_eq!(d.spectrum.variant_label, variants[1].label);
}

#[test]
fn weight_line_compares_with_diamond() {
    let diamond = detail("Diamond").weight;
    assert_eq!(diamond.vs_diamond_percent, Some(0));
    let zirconia = detail("Cubic Zirconia").weight;
    assert_eq!(zirconia.vs_diamond_percent, Some(65));
    assert!(zirconia.line.contains("65 % heavier"), "{}", zirconia.line);
    assert!(zirconia.design_line.is_none());

    let with_design = material_detail(
        "Diamond",
        &BuiltinMaterials,
        &DetailContext {
            stone_width_mm: 6.5,
            design_volume: Some(100.0),
            ..DetailContext::default()
        },
    )
    .expect("detail");
    // 100 mm^3 at SG 3.52 is 1.76 ct.
    assert_eq!(
        with_design.weight.design_line.as_deref(),
        Some("This design: about 1.76 ct at 6.5 mm")
    );
}

/// The Optics card reads the critical angle at the lowest principal index and names it.
#[test]
fn the_optics_card_reads_the_critical_angle_of_the_lowest_index() {
    let row = |name: &str| {
        detail(name)
            .optics
            .rows
            .into_iter()
            .find(|row| row.label == "Critical angle")
            .unwrap_or_else(|| panic!("{name} has a Critical angle row"))
            .value
    };
    let sapphire = GemMaterial::by_name("Sapphire").expect("Sapphire");
    let n_o = sapphire.dispersion.evaluate(LINE_D_NM);
    let n_e = f64::from(sapphire.extraordinary_index_at(LINE_D_NM, n_o));
    assert_eq!(
        row("Sapphire"),
        format!(
            "{:.1}\u{b0} (from n\u{3b5} {:.4}, the lowest index)",
            critical_angle_deg(n_e),
            n_e
        )
    );
    assert_eq!(row("Diamond"), "24.4\u{b0}");
}

#[test]
fn every_built_in_has_a_complete_page() {
    for material in GemMaterial::built_in() {
        let d = detail(&material.name);
        assert!(!d.is_custom);
        assert_eq!(d.optics.rows.len(), 10, "{}", material.name);
        assert!(d.header.chips.len() >= 4, "{}", material.name);
        assert_ne!(d.durability.rows, [] as [DetailRow; 0]);
        assert!(!d.sources.is_empty(), "{}", material.name);
        let text = format!("{d:?}").to_lowercase();
        assert!(!text.contains(concat!("fluor", "esc")), "{}", material.name);
    }
}

/// Every built-in's header names it built-in: the origin comes from the material's own kind,
/// never from missing gem data.
#[test]
fn every_built_in_header_line_ends_in_built_in() {
    for material in GemMaterial::built_in() {
        let header = detail(&material.name).header;
        assert!(
            header.family_line.ends_with("built-in"),
            "{}: {}",
            material.name,
            header.family_line
        );
    }
    assert_eq!(
        detail("Sapphire").header.family_line,
        "Corundum \u{b7} Trigonal \u{b7} uniaxial (\u{2212}) \u{b7} built-in"
    );
}

/// An isotropic stone's birefringence is zero, recorded: the header chip reads "Biref. None"
/// like the Optics card.
#[test]
fn the_birefringence_chip_of_an_isotropic_stone_reads_none() {
    assert_eq!(detail("Diamond").header.chips[1].text, "Biref. None");
}

/// Each way to have no details page has its own reason and sentence.
#[test]
fn a_material_without_a_page_says_why() {
    let mut peridot = GemMaterial::by_name("Peridot").expect("Peridot");
    peridot.optical_character = OpticalCharacter::BiaxialPositive;
    peridot.biaxial_delta_beta_alpha = None;
    let mut cloudy = GemMaterial::new_custom("Cloudy", 1.6, 0.01, 0.0, [0.0; 3]);
    cloudy.scattering_g = 1.0;
    let broken = [peridot, cloudy];
    let lookup = EditorMaterialLookup::new(&broken);
    for (name, expected, sentence) in [
        (
            "Peridot",
            DetailProblem::NoBiaxialSpread,
            "'X' has no details: it is recorded as biaxial, but n\u{3b2} \u{2212} n\u{3b1} is \
             missing. Set it in the Material Editor.",
        ),
        (
            "No Such Gem",
            DetailProblem::NotInCatalogue,
            "'X' is no longer in the material list.",
        ),
        (
            "Cloudy",
            DetailProblem::Unusable(MaterialProblem::ScatteringAsymmetry),
            "'X' has no details: the scattering asymmetry g must be finite with |g| < 1.",
        ),
    ] {
        let problem = material_detail(name, &lookup, &DetailContext::default()).unwrap_err();
        assert_eq!(problem, expected, "{name}");
        assert_eq!(problem.sentence("X"), sentence, "{name}");
    }
    assert!(material_detail("Topaz", &lookup, &DetailContext::default()).is_ok());
}

/// A variant with one absorption band reads "1 band" in the spectrum summary.
#[test]
fn a_one_band_variant_reads_one_band() {
    let host = GemMaterial::new_custom("My Stone", 1.6, 0.012, 0.0, [0.9, 0.9, 0.9]);
    let variant = ColorVariant {
        key: "user.one-band".to_owned(),
        label: "One Band".to_owned(),
        material: host.name.clone(),
        absorption: AbsorptionTensor::isotropic(vec![AbsorptionBand::new(550.0, 40.0, 1.0)]),
        unit: AbsorptionUnit::ModelUnit,
        reference_path_mm: MATERIAL_DEFAULT_REFERENCE_PATH_MM,
        provenance: VariantProvenance::User,
    };
    let custom = [host];
    let lookup = EditorMaterialLookup::new(&custom);
    let ctx = DetailContext {
        user_variants: vec![variant.clone()],
        ..DetailContext::default()
    };
    let d = material_detail_for_variant("My Stone", &lookup, &ctx, &variant.key)
        .expect("the custom material has a details page");
    assert!(
        d.spectrum.summary.starts_with("1 band,"),
        "{}",
        d.spectrum.summary
    );
}

/// One built-in's birefringence reads the same in the header chip, the table cell and the
/// Optics card: the difference of its index curves at the D line.
#[test]
fn the_chip_the_table_and_the_optics_card_agree_on_birefringence() {
    use super::rows::{built_in_rows, row as table_row};
    let rows = built_in_rows();
    for material in GemMaterial::built_in() {
        let name = &material.name;
        let d = detail(name);
        let chip = d.header.chips[1]
            .text
            .strip_prefix("Biref. ")
            .unwrap_or_else(|| panic!("{name}: the second chip is the birefringence"))
            .to_owned();
        let table = table_row(&rows, name).birefringence_text.clone();
        let card = d
            .optics
            .rows
            .iter()
            .find(|row| row.label == "Birefringence")
            .unwrap_or_else(|| panic!("{name} has a Birefringence row"))
            .value
            .clone();
        if material.optical_character == OpticalCharacter::Isotropic {
            assert_eq!(chip, NONE_TEXT, "{name}");
            assert_eq!(table, NONE_TEXT, "{name}");
            assert_eq!(card, NONE_TEXT, "{name}");
            continue;
        }
        let expected = match material.optical_character {
            OpticalCharacter::Isotropic => 0.0,
            OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative => {
                let n_o = material.dispersion.evaluate(LINE_D_NM);
                let n_e = material.extraordinary_index_at(LINE_D_NM, n_o);
                (n_e - n_o).abs()
            }
            OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative => {
                let indicatrix = material
                    .biaxial_indicatrix(LINE_D_NM)
                    .unwrap_or_else(|| panic!("{name}: a biaxial material has an indicatrix"));
                indicatrix.n_gamma - indicatrix.n_alpha
            }
        };
        let expected_chip = format!("{expected:.3}");
        assert_eq!(chip, expected_chip, "{name}: header chip");
        assert_eq!(table, expected_chip, "{name}: table cell");
        let expected_card = format!("{expected:.4}");
        assert!(
            card.starts_with(&expected_card),
            "{name}: the Optics card reads {card:?}, not {expected_card:?}"
        );
        let card_magnitude = card
            .split_whitespace()
            .next()
            .and_then(|token| token.parse::<f64>().ok())
            .unwrap_or_else(|| panic!("{name}: the Optics card shows a number in {card:?}"));
        let card_rounded = (card_magnitude * 1000.0).round() / 1000.0;
        let chip_value = chip
            .parse::<f64>()
            .unwrap_or_else(|_| panic!("{name}: the header chip shows a number in {chip:?}"));
        assert!(
            (card_rounded - chip_value).abs() < 1e-9,
            "{name}: the Optics card {card:?} rounds to {card_rounded}, the header chip {chip:?} and the table {table:?} read {chip_value}"
        );
    }
}

/// The wavelength ticks stand at their wavelengths as vertical gridlines, and the index ticks
/// read as indices inside the plot's own range.
#[test]
fn the_wavelength_ticks_are_vertical_gridlines() {
    let diamond = detail("Diamond");
    let labels = ["400 nm", "500 nm", "600 nm", "700 nm"];
    for ticks in [&diamond.ri.x_ticks, &diamond.spectrum.x_ticks] {
        let texts: Vec<&str> = ticks.iter().map(|tick| tick.text.as_str()).collect();
        assert_eq!(texts, labels);
        for tick in ticks {
            let nm: f32 = tick
                .text
                .trim_end_matches(" nm")
                .parse()
                .expect("a wavelength");
            assert_eq!(tick.position, x_of_wavelength(nm), "{}", tick.text);
        }
    }
    let ri = &diamond.ri;
    assert!(
        !ri.y_ticks.is_empty(),
        "the refractive index plot has its ticks"
    );
    for tick in &ri.y_ticks {
        let index: f32 = tick.text.parse().expect("an index label");
        assert!(
            (ri.bottom..=ri.top).contains(&index),
            "{} outside {}..={}",
            tick.text,
            ri.bottom,
            ri.top
        );
    }
}

/// A non-finite sample breaks the chart line: the path stops there and the next finite sample
/// starts a new `M` sub-path; one sample is a lone `M` and an empty slice an empty string.
#[test]
fn a_nan_sample_breaks_the_path() {
    assert_eq!(
        spectrum_path(&[0.5, f32::NAN, 0.5]),
        "M 0.00 50.00 M 1.00 50.00"
    );
    let index = index_samples_path(&[1.5, f32::NAN, 1.6], 1.4, 1.7);
    assert!(!index.contains("NaN"), "{index}");
    let commands: Vec<&str> = index
        .split_whitespace()
        .filter(|token| token.starts_with(|c: char| c.is_ascii_alphabetic()))
        .collect();
    assert_eq!(commands, ["M", "M"], "{index}");
    let infinite = index_samples_path(&[1.5, f32::INFINITY, 1.6], 1.4, 1.7);
    assert!(!infinite.contains("inf"), "{infinite}");
    assert_eq!(spectrum_path(&[]), "");
    assert_eq!(spectrum_path(&[1.0]), "M 0.00 0.00");
    assert_eq!(index_samples_path(&[], 1.4, 1.7), "");
    assert_eq!(index_samples_path(&[1.7], 1.4, 1.7), "M 0.00 0.00");
}

/// A zero-width or non-finite index range gives the plot's two edge ticks with finite positions.
#[test]
fn a_flat_index_range_gives_the_two_edge_ticks() {
    for (bottom, top) in [(1.5, 1.5), (1.5, f32::NAN), (f32::NAN, 1.5)] {
        let ticks = index_ticks(bottom, top);
        assert_eq!(ticks.len(), 2, "{bottom}..{top}");
        assert_eq!(ticks[0].position, 0.0, "{bottom}..{top}");
        assert_eq!(ticks[1].position, 100.0, "{bottom}..{top}");
    }
    let ticks = index_ticks(1.5, 1.5);
    assert_eq!(ticks[0].text, "1.500");
    assert_eq!(ticks[1].text, "1.500");
}

/// The weight card alone is the page's own figure.
#[test]
fn the_weight_alone_equals_the_weight_of_the_page() {
    let custom = [GemMaterial::new_custom(
        "My Stone",
        1.6,
        0.012,
        0.0,
        [0.9, 0.9, 0.9],
    )];
    let lookup = EditorMaterialLookup::new(&custom);
    for name in ["Diamond", "Peridot", "My Stone"] {
        for custom_sg in [Some(3.52), Some(0.0), None] {
            for design_volume in [None, Some(100.0), Some(0.0)] {
                let ctx = DetailContext {
                    stone_width_mm: 6.5,
                    custom_sg,
                    design_volume,
                    ..DetailContext::default()
                };
                let page = material_detail(name, &lookup, &ctx).expect("a page");
                assert_eq!(
                    weight_of(name, &lookup, &ctx),
                    Some(page.weight),
                    "{name} {custom_sg:?} {design_volume:?}"
                );
            }
        }
    }
    assert_eq!(
        weight_of("No Such Gem", &lookup, &DetailContext::default()),
        None
    );
}

/// An energy band built from an FWHM in cm⁻¹ reads that same FWHM back in its width text.
#[test]
fn a_band_width_reads_its_fwhm() {
    let host = GemMaterial::new_custom("My Stone", 1.6, 0.012, 0.0, [0.9, 0.9, 0.9]);
    let variant = ColorVariant {
        key: "user.energy-band".to_owned(),
        label: "Energy Band".to_owned(),
        material: host.name.clone(),
        absorption: AbsorptionTensor::isotropic(vec![AbsorptionBand::energy(500.0, 3461.0, 1.0)]),
        unit: AbsorptionUnit::ModelUnit,
        reference_path_mm: MATERIAL_DEFAULT_REFERENCE_PATH_MM,
        provenance: VariantProvenance::User,
    };
    let custom = [host];
    let lookup = EditorMaterialLookup::new(&custom);
    let ctx = DetailContext {
        user_variants: vec![variant.clone()],
        ..DetailContext::default()
    };
    let d = material_detail_for_variant("My Stone", &lookup, &ctx, &variant.key)
        .expect("the custom material has a details page");
    let band = &d.spectrum.series[0].bands[0];
    assert_eq!(band.width_text, "FWHM 3461 cm\u{207b}\u{b9}");
    assert_eq!(band.shape, "Gaussian in energy");
}

/// A specific gravity that is zero, negative or not a number reads "Not recorded" on a custom
/// material's page and has no diamond comparison.
#[test]
fn an_unusable_custom_sg_reads_not_recorded() {
    let custom = [GemMaterial::new_custom(
        "My Stone",
        1.6,
        0.012,
        0.0,
        [0.9, 0.9, 0.9],
    )];
    let lookup = EditorMaterialLookup::new(&custom);
    for sg in [Some(0.0), Some(f64::NAN), Some(-2.0)] {
        let ctx = DetailContext {
            custom_sg: sg,
            ..DetailContext::default()
        };
        let weight = material_detail("My Stone", &lookup, &ctx)
            .unwrap_or_else(|_| panic!("My Stone has a details page"))
            .weight;
        assert_eq!(weight.sg_text, "Not recorded", "sg {sg:?}");
        assert_eq!(weight.sg, None, "sg {sg:?}");
        assert_eq!(weight.vs_diamond_percent, None, "sg {sg:?}");
        assert_eq!(weight.line, "Not recorded", "sg {sg:?}");
    }
    let ctx = DetailContext {
        custom_sg: Some(3.52),
        ..DetailContext::default()
    };
    let weight = material_detail("My Stone", &lookup, &ctx)
        .expect("My Stone has a details page")
        .weight;
    assert_eq!(weight.sg_text, "3.52");
    assert_eq!(weight.vs_diamond_percent, Some(0));
    assert_eq!(
        weight.line,
        "3.52: the same weight as diamond at the same size"
    );
}
