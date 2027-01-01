//! Identity pins for the editor logic shared with the browser app (`crates/pleochroma-editor`).
//!
//! They cover the tier-row/format view models, the yield and proportion texts, the validation
//! banner, the tier/preform/material form parsers,
//! a scripted edit sequence (its native TOML and history depth), the cutting-sheet
//! HTML and diagram PNG bytes, the Retarget proposals, and the Optimize result views.
//!
//! The pins check the shared editor logic through the desktop's own paths (re-exports or
//! thin adapters), so a passing run shows that what the desktop shows or writes is
//! unchanged. Hashes are 64-bit FNV-1a over a stable byte form (the raw bytes, or a
//! `Debug` dump), so they do not depend on `std`'s hasher.
//!
//! The pins of the scripted edit sequence, the cutting sheet and diagram bytes, the Retarget
//! proposals and the Optimize views live in the child module `edit_sheet_retarget_optimize`.
//!
//! Some pins hold the bits of the platform math library: `solid_status_is_pinned` dumps the
//! facet planes, whose normals come from the facet angles through `sin` and `cos`,
//! `retarget_output_is_pinned` dumps proposals whose angles, masts and Optimize scores run
//! through the same calls, and the sheet and diagram bytes follow the diagram layout. Other
//! libraries round a few arguments differently from glibc, so those values are recorded and
//! compared on x86_64 Linux with glibc only (`scripts/run_pins.sh`). On another platform
//! `solid_status_is_pinned` is ignored. `retarget_output_is_pinned` still runs there with all its
//! other checks and leaves out only the recorded values. The sheet pin runs on request. On
//! another platform it compares the text, the fonts and the number of drawn elements exactly,
//! and the drawings and pictures by their length.

use super::{
    cut_sheet::{write_cutting_sheet_html, write_diagram_png},
    loading::{
        TierFormFields, design_from_asc_text, material_selection_for_accepted_suggestion,
        parse_angle_only, parse_index_list, parse_new_design_form, parse_preform_form,
        parse_tier_form, parse_tier_target, ri_override_to_preserve,
    },
    material_lookup::{
        material_for_refractive_index, material_guess_candidates, nearest_built_in_material,
    },
    retarget::{self, CrownShift, RetargetMode},
    state::{
        EditorState, angle_nudge_coalesce_key, builtin_preset_names, cutting_instructions_rows,
        design_label_text, design_material_index_from_name, design_material_options,
        design_to_gpu_planes, first_unresolved_meet_name, gear_choice_to_teeth,
        gear_remap_preview, girdle_and_ratio_texts, index_chip_items,
        manufacturability_warnings_tagged, material_name_from_index, parse_design_material_form,
        parse_yield_form, preform_mm_texts, preform_y_offset_mm_text, proportion_verdicts,
        proportions_texts, representative_crown_and_pavilion_angles_deg,
        ri_source_text, status_text_and_is_problem, status_text_and_is_problem_from_solved,
        tier_items, tier_items_from_solved, tier_items_stale_with_last_solved, tier_matches_filter,
        tiers_incomplete_under_proposed_symmetry, yield_report_texts,
        yield_report_texts_from_solved,
    },
    view::{
        facet_count_from_solved, girdle_and_ratio_texts_from_solved, optimize_change_rows,
        optimize_result_rows, optimize_status_text, parse_optimize_weights,
        preform_mm_texts_from_solved, proportions_texts_from_solved,
        try_build_optimize_preview_design,
    },
};
use pleochroma_editor::material::gear_index_from_teeth;
use pleochroma::{
    geometry::meet_solver::{MeetConstraint, SolvedTier},
    optics::{dispersion::DispersionModel, materials::GemMaterial},
};
use pleochroma_cut_core::{
    AngleChange, ConstraintTier, Design, Edit, MaterialSelection, ObjectiveComponents,
    OptimizeOutcome, PreformSpec, RemapRounding,
    native::{DesignExtras, design_to_string},
    templates::TEMPLATES,
};
use pleochroma_editor::{cut_sheet::SheetMaterials, view_model::rows::LastSolve};
use std::{collections::BTreeSet, fmt::Write as _};

fn fnv1a(bytes: &[u8]) -> u64 {
    pleochroma_solid::mesh_cache::fnv1a_64(bytes.iter().copied())
}

fn custom_materials() -> Vec<GemMaterial> {
    let mut garnet = GemMaterial::diamond();
    garnet.name = "My Garnet".to_string();
    garnet.dispersion = DispersionModel::Cauchy {
        a: 1.74,
        b: 0.0,
        c: 0.0,
    };
    vec![garnet]
}

fn custom_sg() -> Vec<(String, f64)> {
    vec![("My Garnet".to_string(), 3.9)]
}

fn template_design(index: usize) -> Design {
    let template = &TEMPLATES[index];
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        template.schedule_meta(),
        template.tiers(),
    )
}

fn tier(name: &str, angle_deg: f64, indices: &[f64], constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// Five fixed designs: three templates, a design with no anchor, and the empty startup design.
///
/// The second template has a girdle width and a custom material, the third an RI override.
fn fixtures() -> Vec<Design> {
    let d0 = template_design(0);
    let mut d1 = template_design(1);
    d1.girdle_diameter_mm = Some(6.5);
    d1.material.name = Some("My Garnet".to_string());
    let mut d2 = template_design(2);
    d2.material.refractive_index_override = Some(1.66);
    let mut d3 = fresh_design();
    d3.tiers = vec![
        tier(
            "P1",
            -40.0,
            &[0.0, 12.0, 24.0],
            MeetConstraint::MeetExisting,
        ),
        tier(
            "C1",
            34.5,
            &[0.0, 12.0],
            MeetConstraint::MeetNamed(vec!["P1".to_string(), "Nope".to_string()]),
        ),
    ];
    vec![d0, d1, d2, d3, fresh_design()]
}

/// The startup design `EditorState::fresh` builds.
fn fresh_design() -> Design {
    Design::fresh(PreformSpec::cylinder(96, 1.5, 1.0, 1.5), 96, 8, 1.54)
}

fn solved(design: &Design) -> Option<Vec<SolvedTier>> {
    design.solve().ok()
}

/// Drops the concave-tier, relation and frosting fields from a `Debug` dump while they hold
/// their flat default.
///
/// The fields are `EditorTierItem::kind`/`tool_line`, `AngleItem::second_line`,
/// `EditorTierItem::relation_text` (with its `relation_seed` and `relation_note`),
/// `EditorTierItem::frosting_text` and `EditorTierItem::constraint_share` (the flag of a target given as a share of the width). A flat
/// row that carries a concave value, a relation, frosting or a share keeps the field in the dump
/// and fails the pin.
/// (The leading space keeps `constraint_kind` out of it.)
fn without_flat_defaults(dump: &str) -> String {
    dump.replace(" kind: 0, ", " ")
        .replace("tool_line: \"\", ", "")
        .replace("relation_text: \"\", ", "")
        .replace("relation_seed: \"\", ", "")
        .replace("relation_note: \"\", ", "")
        // The frosting text of a polished tier, wherever the dump puts it.
        .replace("frosting_text: \"\", ", "")
        .replace(", frosting_text: \"\"", "")
        .replace("second_line: \"\", ", "")
        .replace("index_list: \"\", ", "")
        .replace("constraint_share: false, ", "")
}

/// Compares the hash of each dump with its pin; prints every dump that moved, then fails.
///
/// # Panics
///
/// When a dump has another hash than its pin, or the two lists differ in length.
fn assert_pinned(what: &str, dumps: &[String], pins: &[u64]) {
    let hashes: Vec<u64> = dumps.iter().map(|dump| fnv1a(dump.as_bytes())).collect();
    let moved: Vec<usize> = (0..hashes.len())
        .filter(|&at| pins.get(at) != Some(&hashes[at]))
        .collect();
    for &at in &moved {
        println!("PIN {what}: fixture {at} reads:\n{}", dumps[at]);
    }
    assert!(
        moved.is_empty() && pins.len() == dumps.len(),
        "{what}: fixtures {moved:?} moved; the hashes are now {hashes:?}"
    );
}

/// The text of the panic that `run` has to end in.
fn panic_text(run: impl FnOnce()) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .expect_err("the check panics");
    payload.downcast_ref::<String>().cloned().unwrap_or_default()
}

#[test]
fn a_moved_pin_is_named_and_the_others_are_not() {
    let dumps = ["a", "b", "c"].map(String::from);
    let pins = dumps.each_ref().map(|dump| fnv1a(dump.as_bytes()));
    assert_pinned("rows", &dumps, &pins);
    assert_pinned("rows", &[], &[]);

    let mut wrong = pins;
    wrong[1] = wrong[1].wrapping_add(1);
    let text = panic_text(|| assert_pinned("rows", &dumps, &wrong));
    assert!(
        text.starts_with("rows: fixtures [1] moved; the hashes are now ")
            && text.contains(&pins[1].to_string()),
        "{text}"
    );
    let text = panic_text(|| assert_pinned("rows", &dumps, &pins[..2]));
    assert_eq!(
        text,
        format!("rows: fixtures [2] moved; the hashes are now {pins:?}")
    );
    let text = panic_text(|| assert_pinned("rows", &dumps[..2], &pins));
    assert_eq!(
        text,
        format!(
            "rows: fixtures [] moved; the hashes are now {:?}",
            &pins[..2]
        )
    );
}

fn row_dump(design: &Design, customs: &[GemMaterial]) -> String {
    let n_d = design.effective_refractive_index_with(customs);
    let mut out = String::new();
    let _ = writeln!(out, "{:?}", tier_items(design, n_d));
    let _ = writeln!(
        out,
        "{:?}",
        tier_items_stale_with_last_solved(design, n_d, None, &BTreeSet::new())
    );
    let _ = writeln!(out, "{:?}", manufacturability_warnings_tagged(design, None));
    if let Some(s) = solved(design) {
        let _ = writeln!(out, "{:?}", tier_items_from_solved(design, &s, n_d));
        let last = LastSolve::new(design, s.clone());
        let _ = writeln!(
            out,
            "{:?}",
            tier_items_stale_with_last_solved(design, n_d, last.as_ref(), &BTreeSet::from([0]))
        );
        // The list of indices is a second form of `index_val`, and the tier a row names is
        // checked where the rows are built: both stay out of the dump.
        let cutting_rows: Vec<_> = cutting_instructions_rows(design, &s)
            .into_iter()
            .map(|mut row| {
                row.index_list = slint::SharedString::default();
                row.table_row = 0;
                row
            })
            .collect();
        // Only the cutting rows: the tier rows have a field of this name too.
        let dumped = format!("{cutting_rows:?}").replace(", table_row: 0", "");
        let _ = writeln!(out, "{dumped}");
        let _ = writeln!(
            out,
            "{:?}",
            manufacturability_warnings_tagged(design, Some(&s))
        );
    }
    let _ = writeln!(
        out,
        "{:?}",
        representative_crown_and_pavilion_angles_deg(design)
    );
    let _ = writeln!(
        out,
        "{} {}",
        tiers_incomplete_under_proposed_symmetry(design, 6, false),
        tiers_incomplete_under_proposed_symmetry(design, 8, true)
    );
    let names = ["T".to_string(), "Nope".to_string(), "crown".to_string()];
    let _ = writeln!(out, "{:?}", first_unresolved_meet_name(design, &names));
    for rounding in [
        RemapRounding::Nearest,
        RemapRounding::Floor,
        RemapRounding::Ceil,
    ] {
        let _ = writeln!(
            out,
            "{:?}",
            gear_remap_preview(design, design.meta.gear_teeth, 80, rounding)
                .expect("the gear remap previews")
        );
    }
    without_flat_defaults(&out)
}

#[test]
fn tier_rows_and_formats_are_pinned() {
    let customs = custom_materials();
    let dumps: Vec<String> = fixtures().iter().map(|d| row_dump(d, &customs)).collect();
    // Each fixture's hash covers its tier rows, cutting instructions, warnings and gear remap.
    // Every dump of a tier row carries the whole `EditorTierItem` of `ui/types.slint`, the
    // sentence of its state (`state_text`) and `needs_look` included. The three template
    // fixtures store their tiers in cutting order (pavilion first, table last), and their
    // solved rows carry the culet's small-facet warning, which reads "is only the size of a
    // square ... of the stone's width across". The fourth fixture has no anchor, so its rows
    // carry the missing-anchor sentence, which names Center Point. The last fixture has no
    // tier.
    assert_pinned(
        "tier rows",
        &dumps,
        &[
            3_319_659_177_551_510_502,
            15_232_967_380_032_660_404,
            6_998_137_913_437_653_715,
            17_392_486_380_099_605_386,
            17_206_618_785_430_422_565,
        ],
    );
    // A polished chip's `frosted: false` is taken out of the dump, wherever the dump puts it.
    let chips = format!(
        "{:?}",
        index_chip_items(&[0.0, 12.0, 24.5, 95.999_999_999_9], &[12.0])
    )
    .replace("frosted: false, ", "")
    .replace(", frosted: false", "");
    // The chips hash covers `index_chip_items`, whose labels follow `format_index_value`: a
    // position within 1e-9 of a whole tooth prints as the integer tooth, a fractional one as
    // two decimals.
    assert_eq!(fnv1a(chips.as_bytes()), 6_127_268_990_372_989_396);
}

fn yield_dump(design: &Design, customs: &[GemMaterial]) -> String {
    let sg = custom_sg();
    let materials = SheetMaterials {
        custom: customs,
        specific_gravity: &sg,
    };
    let n_d = design.effective_refractive_index_with(customs);
    let mut out = String::new();
    let _ = writeln!(out, "{:?}", yield_report_texts(design, materials));
    let _ = writeln!(out, "{:?}", proportions_texts(design));
    let _ = writeln!(out, "{:?}", girdle_and_ratio_texts(design));
    let _ = writeln!(out, "{:?}", preform_mm_texts(design));
    if let Some(s) = solved(design) {
        let _ = writeln!(
            out,
            "{:?}",
            yield_report_texts_from_solved(design, &s, materials)
        );
        let _ = writeln!(out, "{:?}", proportions_texts_from_solved(design, &s));
        let _ = writeln!(out, "{:?}", girdle_and_ratio_texts_from_solved(design, &s));
        let _ = writeln!(out, "{:?}", preform_mm_texts_from_solved(design, &s));
        if let Some(props) = design.stone_proportions(&s) {
            let v = proportion_verdicts(design, &s, &props, n_d);
            for verdict in [
                &v.table_pct,
                &v.crown_angle,
                &v.pavilion_angle,
                &v.total_depth_pct,
                &v.girdle_pct,
            ] {
                let _ = writeln!(out, "{} {}", verdict.level, verdict.reason);
            }
        }
    }
    out
}

#[test]
fn yield_and_proportion_texts_are_pinned() {
    let customs = custom_materials();
    let dumps: Vec<String> = fixtures().iter().map(|d| yield_dump(d, &customs)).collect();
    // The templates' meet-point masts, and the girdle figures read at the girdle line
    // (`GirdleReading`), whose thickness is read corner by corner. Fixture 4 (the empty
    // startup design) has the proportion verdicts table 2 / crown -1 / pavilion -1 / total
    // depth 1 / girdle 2: the girdle chip judges the girdle line, and total depth is crown
    // plus pavilion plus girdle.
    assert_pinned(
        "yield and proportion texts",
        &dumps,
        &[
            16_897_768_568_272_466_331,
            11_476_544_941_586_582_461,
            4_253_141_147_723_768_253,
            6_638_080_532_459_035_504,
            15_260_471_493_764_451_430,
        ],
    );
    let misc = format!(
        "{} {} {} {} {}",
        preform_y_offset_mm_text(0.3, Some(4.0)),
        preform_y_offset_mm_text(-0.125, Some(3.3)),
        preform_y_offset_mm_text(0.3, None),
        design_label_text(Some("stone.asc")),
        design_label_text(None)
    );
    assert_eq!(misc, "1.2 -0.4125  stone.asc Untitled design");
}

fn status_dump(design: &Design) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{:?}", status_text_and_is_problem(design));
    if let Some(s) = solved(design) {
        let _ = writeln!(
            out,
            "{:?}",
            status_text_and_is_problem_from_solved(design, &s)
        );
        let _ = writeln!(out, "{}", facet_count_from_solved(design, &s));
    }
    let _ = writeln!(out, "{:?}", design_to_gpu_planes(design));
    out
}

/// The hashes of [`status_dump`] per fixture, of x86_64 Linux with glibc.
///
/// The plane dump (`design_to_gpu_planes`) has one plane per tier in stored order; the
/// template fixtures store their tiers in cutting order, pavilion first and table last.
const SOLID_STATUS_PINS: [u64; 5] = [
    0xef69_19e4_b2b9_d040,
    0x4cfd_7d86_0c96_c610,
    0xdcc7_3c0b_7c25_05da,
    0x2b6f_3e96_7dd0_35c1,
    0xb53d_667f_1bd8_745d,
];

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn solid_status_is_pinned() {
    let got: Vec<u64> = fixtures()
        .iter()
        .map(|d| fnv1a(status_dump(d).as_bytes()))
        .collect();
    let record: Vec<String> = got
        .iter()
        .map(|hash| {
            format!(
                "0x{:04x}_{:04x}_{:04x}_{:04x}",
                hash >> 48,
                (hash >> 32) & 0xffff,
                (hash >> 16) & 0xffff,
                hash & 0xffff
            )
        })
        .collect();
    assert_eq!(
        got,
        SOLID_STATUS_PINS,
        "record as\nconst SOLID_STATUS_PINS: [u64; 5] = [{}];",
        record.join(", ")
    );
}

#[test]
fn the_tier_filter_matches_case_insensitive_text() {
    let filters: Vec<bool> = [
        ("Crown Main", ""),
        ("Crown Main", "  main "),
        ("Crown Main", "MAIN"),
        ("Pavilion", "crown"),
    ]
    .iter()
    .map(|(h, f)| tier_matches_filter(h, f))
    .collect();
    assert_eq!(filters, [true, true, true, false]);
}

fn tier_form_dump() -> String {
    let cases: [(&str, i32, &str, &str, &str); 12] = [
        ("-41.0", 2, "0.65", "P1", "0, 12, 24"),
        ("34.5", 1, "G1, P1", "C1", "0:12:96"),
        ("0", 0, "", "T", ""),
        ("90", 2, "1.0", "G1", "3 x8"),
        ("91", 2, "1.0", "G1", "0"),
        ("abc", 2, "1.0", "G1", "0"),
        ("40", 1, " , ", "C2", "0"),
        ("40", 7, "", "C2", "0"),
        ("40", 3, "2.5", "C3", "0 96"),
        ("40", 2, "1", "Girdle", "0, 0"),
        ("-40", 2, "1", "P9", "5 X4"),
        ("40", 2, "1", "c1/New", "1.5"),
    ];
    let mut out = String::new();
    for (angle, kind, text, name, indices) in cases {
        let form = TierFormFields {
            angle,
            constraint_kind: kind,
            constraint_text: text,
            name,
            indices,
            gear_teeth_abs: 96,
            imported_meet: Some(MeetConstraint::MeetExisting),
            original_notes: Some("note".to_string()),
            other_tier_names: vec!["Girdle".to_string(), "C1".to_string()],
        };
        let _ = writeln!(out, "{:?}", parse_tier_form(form));
        let _ = writeln!(out, "{:?}", parse_tier_target(kind, text));
    }
    for (text, gear) in [
        ("0 12 24", 96),
        ("0:8:64", 64),
        ("90:-12:0", 96),
        ("12 x8", 96),
        ("12 x7", 96),
        ("1; 2, 3", 96),
        ("100", 96),
        ("96, 16, 32, 48", 96),
        ("0, 96", 96),
        ("0:0:5", 96),
        ("x8", 96),
    ] {
        let _ = writeln!(out, "{:?}", parse_index_list(text, gear));
    }
    for text in ["-41.0", " 12 ", "NaN", "inf", "90.01", "-90", "x"] {
        let _ = writeln!(out, "{:?}", parse_angle_only(text));
    }
    out
}

fn preform_and_material_dump() -> String {
    let mut out = String::new();
    for (shape, hw, lw, depth) in [
        (0, "1.2", "1.5", "0.8"),
        (1, "1.0", "1.0", "0.8"),
        (1, "0", "1.0", "0.8"),
        (0, "w", "1", "1"),
    ] {
        let _ = writeln!(out, "{:?}", parse_preform_form(shape, hw, lw, depth, 64));
    }
    let preform = PreformSpec::cylinder(80, 1.5, 1.0, 1.5);
    for (symmetry, material) in [("6", 9), ("8", 0), ("0", 1), ("x", 3), ("4", 99)] {
        let _ = writeln!(
            out,
            "{:?}",
            parse_new_design_form(80, preform.clone(), symmetry, true, material)
        );
    }
    let current = MaterialSelection {
        name: Some("My Garnet".to_string()),
        specific_gravity_override: Some(3.1),
        refractive_index_override: Some(1.8),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    for (girdle, sg) in [("6.5", ""), ("", "3.2"), ("-1", ""), ("x", ""), ("", "0")] {
        let _ = writeln!(out, "{:?}", parse_yield_form(girdle, sg, &current));
    }
    let customs = custom_materials();
    let options = design_material_options(&customs);
    let (custom_ri, materials) = options.split_last().expect("the Custom RI option");
    let historical_label = format!("Custom RI{}", '\u{2026}');
    assert_eq!(custom_ri, "Custom RI...");
    assert!(!materials.iter().any(|name| name == custom_ri || name == &historical_label));
    // Keep the historical spelling in the dump alone. The parser sees the live options below.
    let pinned_options: Vec<_> = materials
        .iter()
        .map(String::as_str)
        .chain(std::iter::once(historical_label.as_str()))
        .collect();
    let _ = writeln!(out, "{pinned_options:?} {:?}", builtin_preset_names());
    for (index, ri) in [(0, ""), (1, "1.9"), (5, "x"), (40, "0.9"), (-1, "")] {
        let _ = writeln!(
            out,
            "{:?}",
            parse_design_material_form(index, ri, &options, &current)
        );
    }
    for name in [Some("diamond"), Some("My Garnet"), Some("Nope"), None] {
        let _ = writeln!(
            out,
            "{} {}",
            design_material_index_from_name(name, &options),
            ri_source_text(
                &MaterialSelection {
                    name: name.map(str::to_string),
                    specific_gravity_override: None,
                    refractive_index_override: None,
                    body_color_override: None,
                    body_color_bands_override: None,
                    absorption_path_scale_override: None,
                    color_pattern_override: None,
                    color_variant_override: None,
                },
                &customs
            )
        );
    }
    let _ = writeln!(out, "{}", ri_source_text(&current, &customs));
    // One index before the list to one past its end: every built-in and both out-of-range
    // sides, however long the catalogue grows.
    let past_end = i32::try_from(builtin_preset_names().len()).expect("the preset list fits i32");
    for index in -1..=past_end {
        let _ = write!(out, "{:?},", material_name_from_index(index));
    }
    for (preset, custom) in [(0, ""), (5, ""), (6, "50"), (6, "-3"), (9, "x"), (-2, "72")] {
        let _ = writeln!(out, "{:?}", gear_choice_to_teeth(preset, custom));
    }
    for teeth in [96, 80, 77, 72, 64, 120, 50, -96] {
        let _ = write!(out, "{},", gear_index_from_teeth(teeth));
    }
    out
}

fn material_search_dump() -> String {
    let mut out = String::new();
    for n_d in [1.54, 1.76, 1.72, 2.16, 1.9, 2.417, 1.62] {
        let _ = writeln!(
            out,
            "{:?} {:?} {:?} {:?} {:?}",
            nearest_built_in_material(n_d, 0.02),
            material_guess_candidates(n_d, 0.05),
            material_for_refractive_index(n_d).map(|(name, gem)| (name, gem.name)),
            ri_override_to_preserve("Quartz", n_d),
            material_selection_for_accepted_suggestion("Sapphire", n_d, &MaterialSelection::none())
        );
    }
    let asc = crate::gui::batch::test_records::ASC_TEXT;
    match design_from_asc_text("pin.asc", asc, Some("1.25")) {
        Ok(loaded) => {
            let _ = writeln!(
                out,
                "{:?} {:?} {:?} {} {:?}",
                loaded.design.tiers,
                loaded.design.preform,
                loaded.design.meta,
                loaded.used_placeholder,
                loaded.asc_filename
            );
        }
        Err(e) => {
            let _ = writeln!(out, "{e}");
        }
    }
    out
}

/// The tier, preform, material and search form parsers keep their pinned output. A moved
/// hash prints the dump it covers, with the prefix `PIN form parsing:`.
#[test]
fn form_parsing_is_pinned() {
    let dumps = [
        tier_form_dump(),
        preform_and_material_dump(),
        material_search_dump(),
    ];
    // The material dump lists every built-in by name and index, including the zoned Ametrine.
    // The lists are sorted by name (`builtin_preset_names`, `design_material_options`), so
    // every index names one material: a new built-in shifts the indices after it and moves the
    // second hash. The search ranks the nearest material first. The tier form's `Err` rows
    // print `FormError { field, message }`.
    assert_pinned(
        "form parsing",
        &dumps,
        &[
            12_918_455_007_743_966_003,
            5_782_335_196_571_693_413,
            11_266_665_049_657_843_066,
        ],
    );
}

mod edit_sheet_retarget_optimize;
