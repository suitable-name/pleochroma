//! Rows for the texts and stored fields of the built-in data files `data/chromophores.toml` and
//! `data/color_variants/*.toml`: the strings the panels and popovers show
//! carry no working notes, and the facts a source line states are the stored numbers.

use pleochroma::optics::materials::{GemMaterial, variants::built_in_variants};
use toml::{Table, Value};

use crate::support::{Doc, crate_root};

const CHROMOPHORES: &str = "data/chromophores.toml";
const QUARTZ_GROUP: &str = "data/color_variants/quartz_diamond_opal_synthetics_glass.toml";
const GARNET_GROUP: &str = "data/color_variants/garnet_peridot_zircon_benitoite_tanzanite.toml";
const BERYL_GROUP: &str = "data/color_variants/beryl_topaz_tourmaline_andalusite.toml";

fn parse(rel: &str) -> Table {
    toml::from_str(Doc::open(rel).text())
        .unwrap_or_else(|error| panic!("{rel} does not parse: {error}"))
}

/// Every string of `value` with the key it sits under.
fn collect_strings(value: &Value, key: &str, out: &mut Vec<(String, String)>) {
    match value {
        Value::String(text) => out.push((key.to_owned(), text.clone())),
        Value::Array(items) => {
            for item in items {
                collect_strings(item, key, out);
            }
        }
        Value::Table(table) => {
            for (name, item) in table {
                collect_strings(item, name, out);
            }
        }
        _ => {}
    }
}

fn strings_of(rel: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    collect_strings(&Value::Table(parse(rel)), "", &mut out);
    out
}

fn array<'a>(table: &'a Table, key: &str) -> &'a [Value] {
    table
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

fn tables<'a>(table: &'a Table, key: &str) -> impl Iterator<Item = &'a Table> {
    array(table, key).iter().filter_map(Value::as_table)
}

fn text<'a>(table: &'a Table, key: &str) -> &'a str {
    table.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// A TOML number, whether it is written as a float or as an integer.
fn number(value: &Value) -> f64 {
    value
        .as_float()
        .or_else(|| {
            value
                .as_integer()
                .and_then(|whole| i32::try_from(whole).ok())
                .map(f64::from)
        })
        .expect("a number")
}

fn field(table: &Table, key: &str) -> f64 {
    number(
        table
            .get(key)
            .unwrap_or_else(|| panic!("the table has no {key}")),
    )
}

/// The variant entries of one group file.
fn variants_of(rel: &str) -> Vec<Table> {
    tables(&parse(rel), "variant").cloned().collect()
}

fn group_files() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(crate_root().join("data/color_variants"))
        .expect("the group folder exists")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            std::path::Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        })
        .map(|name| format!("data/color_variants/{name}"))
        .collect();
    names.sort();
    names
}

fn variant(rel: &str, key: &str) -> Table {
    variants_of(rel)
        .into_iter()
        .find(|entry| text(entry, "key") == key)
        .unwrap_or_else(|| panic!("{rel} has no variant {key}"))
}

fn sources(entry: &Table) -> Vec<String> {
    array(entry, "sources")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The `(centre_nm, peak)` pairs of one ray of a variant entry.
fn bands(entry: &Table, ray: &str) -> Vec<(f64, f64)> {
    let absorption = entry
        .get("absorption")
        .and_then(Value::as_table)
        .expect("the variant has an absorption table");
    tables(absorption, ray)
        .map(|band| (field(band, "center_nm"), field(band, "peak")))
        .collect()
}

/// The first chromophore `id` of the host `host_id` in the chromophore catalogue.
fn chromophore(catalogue: &Table, host_id: &str, id: &str) -> Table {
    let host = tables(catalogue, "host")
        .find(|host| text(host, "id") == host_id)
        .unwrap_or_else(|| panic!("no host {host_id}"));
    tables(host, "chromophore")
        .find(|entry| text(entry, "id") == id)
        .cloned()
        .unwrap_or_else(|| panic!("no chromophore {id} on {host_id}"))
}

/// Whether `text` writes a temperature as a bare `C` (`800 C`, `~800 C`) instead of `°C`.
fn has_bare_celsius(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    chars.iter().enumerate().any(|(index, &c)| {
        c == 'C'
            && chars
                .get(index + 1)
                .is_none_or(|next| !next.is_alphanumeric())
            && chars[..index]
                .iter()
                .rev()
                .find(|before| **before != ' ')
                .is_some_and(char::is_ascii_digit)
    })
}

/// Whether `text` holds `see D<number>`, a pointer into a working document.
fn points_into_working_notes(lower: &str) -> bool {
    lower
        .match_indices("see d")
        .any(|(index, hit)| lower[index + hit.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

/// The strings of the chromophore catalogue are shown in the panels and the Sources
/// popover. None of them names a lamp or a glow (those remarks live in TOML comments), points
/// into a working document (`see D17`, `see Discrepancies`) or says whose conversion it is.
#[test]
fn catalogue_strings_carry_no_lamp_remarks_or_working_notes() {
    let strings = strings_of(CHROMOPHORES);
    assert!(
        strings.len() > 1000,
        "the catalogue is read: {}",
        strings.len()
    );
    for (key, text) in &strings {
        let lower = text.to_lowercase();
        for banned in ["glow", "lamp", "discrepanc", "is mine", "digest's"] {
            assert!(!lower.contains(banned), "{key}: {banned:?} in {text:?}");
        }
        assert!(
            !points_into_working_notes(&lower),
            "{key}: a pointer into a working document in {text:?}"
        );
    }
    let zirconium_site = strings
        .iter()
        .any(|(key, text)| key == "site" && text == "Zr4+ site (8-fold coordination)");
    assert!(zirconium_site, "the zirconium site text is the plain one");
}

/// The `conditions` of a treatment are shown in the panel: no pointer to the Report or
/// its digest, no `(unverified)`, and one degree notation (`°C`, never `800 C` or `~800 C`).
#[test]
fn treatment_conditions_are_plain_and_use_one_degree_notation() {
    let conditions: Vec<String> = strings_of(CHROMOPHORES)
        .into_iter()
        .filter(|(key, _)| key == "conditions")
        .map(|(_, text)| text)
        .collect();
    assert!(conditions.len() >= 10, "{} conditions", conditions.len());
    for text in &conditions {
        let lower = text.to_lowercase();
        for banned in ["report", "digest", "unverified", "~"] {
            assert!(!lower.contains(banned), "{banned:?} in {text:?}");
        }
        assert!(!has_bare_celsius(text), "a bare C in {text:?}");
    }
    assert!(conditions.iter().any(|text| text.contains("°C")));
    assert!(has_bare_celsius("annealing at ~800 C"));
    assert!(!has_bare_celsius("annealing at 800°C, Cr3+"));
}

/// The `.csv` tokens of a source string (`(data/reference_spectra/x.csv)` gives the path).
fn csv_tokens(source: &str) -> Vec<&str> {
    source
        .split_whitespace()
        .map(|token| token.trim_matches(|c: char| "(),;:".contains(c)))
        .filter(|token| token.contains(".csv"))
        .collect()
}

/// The lines under a variant name and in its tooltips are citations: the first line
/// is a short sentence with no repository path or link, no line carries process notes or change
/// history, and a spectrum file is always spelled `data/reference_spectra/<file>` (a follow-on
/// `..._eparc.csv` after a full path is the one shorthand).
#[test]
fn variant_sources_are_plain_citations_with_one_path_style() {
    let (mut entries, mut files) = (0, 0);
    for rel in group_files() {
        for entry in variants_of(&rel) {
            let key = text(&entry, "key").to_owned();
            let lines = sources(&entry);
            let first = lines.first().unwrap_or_else(|| panic!("{key}: no sources"));
            for banned in ["http", ".csv", "data/", "docs/"] {
                assert!(!first.contains(banned), "{key}: {banned:?} in {first:?}");
            }
            entries += 1;
            for line in &lines {
                let lower = line.to_lowercase();
                for banned in [
                    "owner rule",
                    "repo report",
                    "user-delivered",
                    "search summary",
                    "could not be verified",
                    "until 2026",
                    "since 2026",
                    "crates/pleochroma",
                ] {
                    assert!(!lower.contains(banned), "{key}: {banned:?} in {line:?}");
                }
                for (index, _) in line.match_indices("reference_spectra/") {
                    assert!(line[..index].ends_with("data/"), "{key}: {line:?}");
                }
                for token in csv_tokens(line) {
                    files += 1;
                    assert!(
                        token.starts_with("data/reference_spectra/")
                            || token.starts_with('_')
                            || token.starts_with("..."),
                        "{key}: the file {token:?} is not spelled data/reference_spectra/<file>"
                    );
                }
            }
        }
    }
    assert!(entries > 100, "{entries} variants read");
    assert!(files > 50, "{files} spectrum files read");
}

/// The header of the quartz group says the entries from measured spectra are also
/// `estimated = true`, and every entry of the file is; the diamond entries are in `diamond.toml`
/// (the header says so and the quartz group holds none); the Zircon Blue comment gives the
/// stored e-ray numbers; the Spessartine comment calls a Mn2.79 Fe0.07 sample Mn-rich.
#[test]
fn group_comments_state_what_the_fields_hold() {
    let header = Doc::open(QUARTZ_GROUP);
    header.require("orange) are also true, because their strength is chosen for the look");
    assert!(!header.contains("are false"));
    header.require("diamond is in diamond.toml");
    header.require("Diamond entries are in diamond.toml");
    for entry in variants_of(QUARTZ_GROUP) {
        let key = text(&entry, "key");
        assert_ne!(
            text(&entry, "material"),
            "Diamond",
            "{key} belongs in diamond.toml"
        );
        assert_eq!(
            entry.get("estimated").and_then(Value::as_bool),
            Some(true),
            "{key}"
        );
    }
    let diamond = variants_of("data/color_variants/diamond.toml");
    assert_ne!(diamond.len(), 0, "diamond.toml holds the diamond variants");
    assert!(
        diamond
            .iter()
            .all(|entry| text(entry, "material") == "Diamond")
    );

    let garnet = Doc::open(GARNET_GROUP);
    let visible = bands(&variant(GARNET_GROUP, "zircon.blue"), "e_ray");
    let weak: Vec<f64> = visible
        .iter()
        .filter(|(c, _)| *c > 400.0)
        .map(|(_, p)| *p)
        .collect();
    let (low, high) = weak
        .iter()
        .fold((f64::MAX, 0.0_f64), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    garnet.require(&format!(
        "(peaks {low:.3} to {high:.3} per mm; a 387 nm band of 0.12 per mm)"
    ));
    assert!(
        visible
            .iter()
            .any(|(c, p)| (*c - 387.0).abs() < 1.0 && (*p - 0.12).abs() < 0.005)
    );
    assert!(!garnet.contains("Fe- and Mn-rich"));
    garnet.require("Mn-rich with a little Fe");
    let spessartine = variant(GARNET_GROUP, "spessartine_garnet.reddish_orange");
    assert!(
        sources(&spessartine)
            .iter()
            .any(|line| line.contains("Mn2.79 Fe0.07"))
    );
}

/// A colorless variant (no band in either ray) stores no `beta_ray`, so the loaded
/// tensor is not trichroic (`beta_ray.is_some()` selects the biaxial branch and sets
/// `has_beta_ray` in the GPU buffer). The Topaz Colorless entry is one of them.
#[test]
fn colorless_variants_store_no_beta_ray() {
    for rel in group_files() {
        for entry in variants_of(&rel) {
            let absorption = entry
                .get("absorption")
                .and_then(Value::as_table)
                .expect("the variant has an absorption table");
            let empty = |ray: &str| array(absorption, ray).is_empty();
            if empty("o_ray") && empty("e_ray") {
                let key = text(&entry, "key");
                assert!(
                    !absorption.contains_key("beta_ray"),
                    "{key} stores an empty beta_ray"
                );
            }
        }
    }
    let mut colorless = Vec::new();
    for material in GemMaterial::built_in() {
        for loaded in built_in_variants(&material.name) {
            let tensor = &loaded.absorption;
            if tensor.o_ray.is_empty() && tensor.e_ray.is_empty() {
                assert!(tensor.beta_ray.is_none(), "{} is trichroic", loaded.key);
                if loaded.key == "topaz.colorless" {
                    assert!(!tensor.is_pleochroic, "topaz.colorless is pleochroic");
                }
                colorless.push(loaded.key);
            }
        }
    }
    assert!(
        colorless.iter().any(|key| key == "topaz.colorless"),
        "{colorless:?}"
    );
}

/// The keys whose value is a float in every data file.
const FLOAT_FIELDS: [&str; 16] = [
    "center_nm",
    "centre_nm",
    "width_nm",
    "fwhm_cm1",
    "peak",
    "peak_coeff",
    "reference_path_mm",
    "sigma_cm2",
    "conc_max",
    "density_g_cm3",
    "formula_weight_g_mol",
    "sites_per_fu",
    "pair_z",
    "fit_residual_de00",
    "max_intensity",
    "fraction",
];

/// Collects `file: key = value` for every float field written as an integer under `value`.
fn integer_float_fields(value: &Value, key: &str, file: &str, out: &mut Vec<String>) {
    match value {
        Value::Integer(whole) if FLOAT_FIELDS.contains(&key) => {
            out.push(format!("{file}: {key} = {whole}"));
        }
        Value::Array(items) => {
            for item in items {
                integer_float_fields(item, key, file, out);
            }
        }
        Value::Table(table) => {
            for (name, item) in table {
                integer_float_fields(item, name, file, out);
            }
        }
        _ => {}
    }
}

/// The data files are LF text (no carriage return in any byte), every float field is
/// written as a float, and `.gitattributes` tells git the `.toml` data is LF on every platform.
#[test]
fn the_shipped_data_files_are_lf_with_float_literals() {
    let groups = group_files();
    assert_eq!(
        groups.len(),
        6,
        "a new group file is covered here: {groups:?}"
    );
    let mut files = vec![
        CHROMOPHORES.to_owned(),
        "data/color_variants.toml".to_owned(),
    ];
    files.extend(groups);
    let mut integers = Vec::new();
    for rel in &files {
        let bytes = std::fs::read(crate_root().join(rel))
            .unwrap_or_else(|error| panic!("{rel} cannot be read: {error}"));
        if let Some(offset) = bytes.iter().position(|byte| *byte == b'\r') {
            let line = bytes[..offset].split(|byte| *byte == b'\n').count();
            panic!("{rel}: line {line} has a carriage return");
        }
        integer_float_fields(&Value::Table(parse(rel)), "", rel, &mut integers);
    }
    assert!(
        integers.is_empty(),
        "float fields written as integers: {integers:?}"
    );
    let attributes = std::fs::read_to_string(crate_root().join("../../.gitattributes"))
        .expect(".gitattributes is at the repository root");
    assert!(
        attributes
            .lines()
            .any(|line| line.trim() == "crates/pleochroma/data/**/*.toml text eol=lf"),
        ".gitattributes has no LF rule for the data TOML files"
    );
}

/// The numbers a source line states give the stored values: the Ce yellow and orange
/// peaks are 0.906 times 8.0 cm^-1 per wt% `CeO2` at 0.3 and 0.55 wt%; the Chrome tourmaline
/// peaks are 18 and 20 cm^-1 per wt% `Cr2O3` at 0.284 wt%; the andradite V3+ band is the grossular value
/// (13.0) set to 12.0; the ruby R2 line is 692.9 nm in the emission and the text says so.
#[test]
fn source_line_numbers_give_the_stored_values() {
    for (key, wt, stated) in [
        (
            "cubic_zirconia.ce_yellow",
            0.3,
            "0.906 times 8.0 cm^-1 x 0.3 wt%",
        ),
        (
            "cubic_zirconia.ce_orange",
            0.55,
            "0.906 times 8.0 cm^-1 x 0.55 wt%",
        ),
    ] {
        let entry = variant(QUARTZ_GROUP, key);
        assert!(
            sources(&entry).iter().any(|line| line.contains(stated)),
            "{key}"
        );
        let peak = bands(&entry, "o_ray")[0].1;
        let expected = 0.906 * 8.0 * wt / 10.0;
        assert!(
            (peak - expected).abs() < 1e-3,
            "{key}: {peak} against {expected}"
        );
    }
    let chrome = variant(BERYL_GROUP, "tourmaline.chrome");
    assert!(
        sources(&chrome)
            .iter()
            .any(|line| { line.contains("18 and 20 cm^-1 per wt% Cr2O3 at 0.284 wt%") })
    );
    for ((centre, peak), per_wt) in bands(&chrome, "o_ray").into_iter().zip([18.0, 20.0]) {
        let expected = per_wt * 0.284 / 10.0;
        assert!(
            (peak - expected).abs() < 1e-3,
            "{centre} nm: {peak} against {expected}"
        );
    }

    let catalogue = parse(CHROMOPHORES);
    let first_peak = |host: &str| {
        let entry = chromophore(&catalogue, host, "V3+");
        field(tables(&entry, "band").next().expect("a band"), "peak_coeff")
    };
    let (grossular, andradite) = (
        first_peak("garnet_grossular"),
        first_peak("garnet_andradite"),
    );
    assert!((grossular - 13.0).abs() < 1e-9 && (andradite - 12.0).abs() < 1e-9);
    let note = chromophore(&catalogue, "garnet_andradite", "V3+");
    let band = tables(&note, "band").next().expect("a band");
    assert!(text(band, "source").contains("from grossular (13.0) and set to 12.0"));

    let ruby = chromophore(&catalogue, "corundum", "Cr3+");
    let emission = tables(&ruby, "fluorescence").next().expect("an emission");
    let lines: Vec<f64> = array(emission, "emission_nm").iter().map(number).collect();
    assert!(lines.len() == 2 && (lines[0] - 694.3).abs() < 1e-9 && (lines[1] - 692.9).abs() < 1e-9);
    let note = text(emission, "source");
    assert!(note.contains("R2 692.9 nm (the GIA absorption sample resolves 692.8 nm)"));
    let r_lines = tables(&ruby, "band")
        .find(|band| {
            band.get("centre_nm")
                .is_some_and(|c| (number(c) - 693.3).abs() < 0.01)
        })
        .expect("the merged R-line band");
    assert!(text(r_lines, "source").contains("(692.8/694.3 nm, 1.5 nm instrument resolution)"));
}
