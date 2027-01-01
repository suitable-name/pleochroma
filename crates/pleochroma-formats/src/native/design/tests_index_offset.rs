//! The offset of the index wheel is `gear_index_offset` in Rust and `gear_reference_angle` in
//! every design file: the rename of the field must not touch a single byte of a file.

use super::*;

/// A design file as the writer produced it before the field was renamed: the head and the
/// first tier of the `stardust-41-076` fixture of the workspace, whose index wheel is offset
/// by 48 teeth. The text is a literal, so it records the bytes of the code before the rename.
const FILE_BEFORE_THE_RENAME: &str = r#"format = "pleochroma-design"
version = 1

[meta]
title = "41.076 Stardust"
designer = "Durham, Dennis"
designer_info = "Durham, Dennis; SDMGS Pegmatite, Apr 1996, p26"
source_citation = "SDMGS Pegmatite, Apr 1996, p26"
source_url = "https://facetdiagrams.org/diagram/41-076-stardust/"
source_design_id = "106713"
shape = "Long Octagon"
notes = "Converter provenance: the enclosing block was inferred from the recorded cut, with 5% clearance on each axis. It is not measured rough and must not be used as a real yield target. Physical dimensions and material composition were not inferred."

[preform]
half_width = 0.806108218544485
length_over_width = 1.302554388814097
depth = 1.971253402655365
y_offset = 0.0

[preform.shape]
kind = "block"

[material]

[schedule]
gemcad_version = "4.51"
gear_teeth = 96
gear_reference_angle = 48.0
symmetry_order = 2
mirror = true
refractive_index = 1.54
headers = [
    "PC 41.076 Stardust",
    "Durham, Dennis: SDMGS Pegmatite, Apr 96, p26",
]
footnotes = []

[[tiers]]
name = "1"
angle_deg = 55.0
indices = [
    34.0,
    62.0,
    82.0,
    14.0,
]
original_notes = ""
tier_id = 0

[tiers.constraint]
kind = "scale_reference"
mast = 0.64988

[tiers.imported_meet]
kind = "meet_existing"
"#;

/// A file saved before the rename loads with the same offset (48 teeth, read from the key
/// `gear_reference_angle`), and saving it again gives the same bytes: the key keeps its
/// spelling and its place.
///
/// Fails when the field loses its `serde` rename: the reader then looks for the key
/// `gear_index_offset`, refuses the file, and the writer would spell the new name.
#[test]
fn a_file_saved_before_the_rename_loads_the_same_offset_and_saves_the_same_bytes() {
    let file = parse(FILE_BEFORE_THE_RENAME).expect("the old file parses");
    assert_eq!(file.schedule.gear_teeth, 96);
    assert_eq!(
        file.schedule.gear_index_offset.to_bits(),
        48.0_f64.to_bits()
    );
    let saved = to_string(&file).expect("the file serializes");
    assert_eq!(
        saved, FILE_BEFORE_THE_RENAME,
        "the bytes of the file did not change"
    );
}

/// The offset is written under the key `gear_reference_angle` and never under the new name,
/// in the line where it always stood (between the tooth count and the symmetry order).
#[test]
fn the_offset_is_written_under_its_original_key() {
    let mut file = parse(FILE_BEFORE_THE_RENAME).expect("the old file parses");
    file.schedule.gear_index_offset = 3.0;
    let saved = to_string(&file).expect("the file serializes");
    assert!(
        saved.contains("gear_teeth = 96\ngear_reference_angle = 3.0\nsymmetry_order = 2\n"),
        "{saved}"
    );
    assert!(!saved.contains("gear_index_offset"), "{saved}");
}
