//! Tests for the instructions, the done marks, the sheet and the diagram.
//!
//! They run on the standard round brilliant template, whose eight tiers are, in tier
//! order: 0 Pavilion Main, 1 Girdle, 2 Lower Girdle, 3 Culet, 4 Upper Girdle, 5 Crown Main,
//! 6 Star, 7 Table.

mod fixtures;
mod upgrade;

use pleochroma_cut_core::design::TierRef;

use super::*;
use crate::design_state::set_angle_from_text;
use fixtures::{solve_now, solved_template, unsolved_template};

/// The Crown Main tier.
const CROWN: usize = 5;

// ---- rows -------------------------------------------------------------------------------

#[test]
fn nothing_is_offered_before_the_design_is_solved() {
    let state = unsolved_template();
    assert_eq!(instruction_rows(&state), Err(NotSolved));
    assert_eq!(summary(&state), Err(NotSolved));
    assert!(cutting_sheet_html(&state, "").is_err());
    assert_eq!(diagram_png(&state), Err(CutError::NotSolved));
    assert!(diagram_job(&state, None, 100, 40).is_err());
}

#[test]
fn rows_of_a_solved_template_follow_the_cutting_order() {
    let state = solved_template();
    let rows = instruction_rows(&state).expect("rows");
    assert_eq!(rows.len(), 8);
    for (position, row) in rows.iter().enumerate() {
        assert_eq!(row.step, position);
        assert_ne!(row.code, "");
        assert!(row.angle_text.ends_with('\u{b0}'), "{}", row.angle_text);
        assert!(!row.angle_text.starts_with('-'), "{}", row.angle_text);
        assert!(!row.done && !row.changed);
    }
    // The first row opens the first section; a header appears only where it changes.
    assert!(rows[0].section_start);
    for pair in rows.windows(2) {
        assert_eq!(pair[1].section_start, pair[1].section != pair[0].section);
    }
    // Every flat tier appears exactly once.
    let mut tiers: Vec<usize> = rows.iter().filter_map(|row| row.tier_index).collect();
    tiers.sort_unstable();
    assert_eq!(tiers, (0..8).collect::<Vec<_>>());
    // Index positions are dash-joined and zero-padded (`96-08-16` style).
    let plan = plan(&state).expect("plan");
    let many = plan
        .steps
        .iter()
        .position(|step| step.indices.len() > 1)
        .expect("a tier with several indices");
    assert!(
        rows[many].index_text.contains('-'),
        "{}",
        rows[many].index_text
    );
    assert!(
        rows[many]
            .index_text
            .split('-')
            .all(|part| part.len() >= 2 && part.chars().all(|c| c.is_ascii_digit() || c == '.')),
        "{}",
        rows[many].index_text
    );
}

#[test]
fn index_position_zero_is_written_as_the_tooth_count() {
    let state = solved_template();
    let plan = plan(&state).expect("plan");
    let mut step = plan.steps[0].clone();
    step.indices.truncate(1);
    step.indices[0].value = 0.0;
    assert_eq!(
        index_text(&step, plan.gear_teeth),
        plan.gear_teeth.to_string()
    );
    assert_ne!(plan.gear_teeth, 0);
}

#[test]
fn a_stale_solve_gives_no_rows() {
    let mut state = solved_template();
    set_angle_from_text(&mut state, CROWN, "33").expect("edit");
    assert_eq!(instruction_rows(&state), Err(NotSolved));
}

#[test]
fn a_tool_row_says_tool_unless_it_has_a_note() {
    let state = solved_template();
    let mut step = plan(&state).expect("plan").steps[0].clone();
    step.tool_line = Some("CYL  \u{b7}  azimuth +0.00\u{b0}".into());
    step.notes.clear();
    assert_eq!(
        super::rows::row_notes(&step),
        "Tool CYL  \u{b7}  azimuth +0.00\u{b0}"
    );
    step.notes = "slow".into();
    assert_eq!(super::rows::row_notes(&step), "slow");
}

// ---- progress ---------------------------------------------------------------------------

#[test]
fn marks_survive_a_restart() {
    let mut state = solved_template();
    let steps = plan(&state).expect("plan").steps.clone();
    sync_progress(&state);
    assert!(state.cutting.progress.is_bound());
    state.cutting.progress.set_done(&steps[0], true);
    assert_eq!(state.cutting.progress.done_count(&steps), 1);

    // A fresh store (a new process) reads the file back.
    state.cutting = CuttingState::default();
    let rows = instruction_rows(&state).expect("rows");
    assert!(rows[0].done);
    assert!(rows[1..].iter().all(|row| !row.done));
    let summary = summary(&state).expect("summary");
    assert_eq!((summary.done, summary.total), (1, 8));
    assert_eq!(summary.text, "1 of 8 Facets Done");
    assert_eq!(summary.next_step, 1);
    assert!(!summary.all_done);
}

#[test]
fn a_mark_whose_values_changed_is_ignored() {
    let mut state = unsolved_template();
    // An id keeps the marks under one file across edits (without one the text hash
    // changes with the edit and the marks are simply gone).
    state.document.metadata.id = "00000000-0000-4000-8000-000000000001".to_owned();
    solve_now(&mut state);
    let before = plan(&state).expect("plan");
    let position = before
        .steps
        .iter()
        .position(|step| step.tier == TierRef::Flat(CROWN))
        .expect("the crown step");
    sync_progress(&state);
    state
        .cutting
        .progress
        .set_done(&before.steps[position], true);
    assert!(state.cutting.progress.is_done(&before.steps[position]));

    set_angle_from_text(&mut state, CROWN, "33").expect("edit");
    solve_now(&mut state);
    let rows = instruction_rows(&state).expect("rows");
    let row = rows
        .iter()
        .find(|row| row.tier_index == Some(CROWN))
        .expect("the crown row");
    assert!(!row.done);
    assert!(row.changed);
    let summary = summary(&state).expect("summary");
    assert_eq!(summary.done, 0);
    assert_eq!(summary.changed, 1);
    assert!(
        summary.text.contains("1 Changed Since Marked"),
        "{}",
        summary.text
    );

    // Marking it again replaces the old mark.
    let after = plan(&state).expect("plan");
    let step = after
        .steps
        .iter()
        .find(|step| step.tier == TierRef::Flat(CROWN))
        .expect("step");
    state.cutting.progress.set_done(step, true);
    assert!(state.cutting.progress.is_done(step));
}

#[test]
fn toggle_and_reset() {
    let state = solved_template();
    let steps = plan(&state).expect("plan").steps.clone();
    sync_progress(&state);
    let progress = &state.cutting.progress;
    assert!(progress.toggle_done(&steps[2]));
    assert!(progress.is_done(&steps[2]));
    assert!(!progress.toggle_done(&steps[2]));
    assert!(!progress.is_done(&steps[2]));

    for step in &steps {
        progress.set_done(step, true);
    }
    assert_eq!(progress.done_count(&steps), steps.len());
    assert!((progress.progress_fraction(&steps) - 1.0).abs() < f32::EPSILON);
    assert_eq!(progress.resume_position(&steps), steps.len() - 1);
    let all = summary(&state).expect("summary");
    assert!(all.all_done);

    progress.reset();
    assert_eq!(progress.done_count(&steps), 0);
    assert_eq!(progress.resume_position(&steps), 0);
    let mut state = state;
    state.cutting = CuttingState::default();
    assert_eq!(summary(&state).expect("summary").done, 0);
}

#[test]
fn a_corrupt_progress_file_reads_as_no_marks() {
    let state = solved_template();
    let steps = plan(&state).expect("plan").steps.clone();
    sync_progress(&state);
    state.cutting.progress.set_done(&steps[0], true);
    let dir = state.platform().app_dirs().files.join("cut_progress");
    let file = std::fs::read_dir(&dir)
        .expect("progress dir")
        .next()
        .expect("one file")
        .expect("entry")
        .path();
    std::fs::write(&file, "{ not json").expect("corrupt it");

    let mut state = state;
    state.cutting = CuttingState::default();
    assert_eq!(summary(&state).expect("summary").done, 0);
}

#[test]
fn marks_made_before_the_design_got_an_id_are_adopted() {
    let mut state = solved_template();
    let steps = plan(&state).expect("plan").steps.clone();
    sync_progress(&state);
    state.cutting.progress.set_done(&steps[3], true);

    // The first save stamps an id; the text (and so the legacy key) is unchanged.
    state.document.metadata.id = "00000000-0000-4000-8000-0000000000aa".to_owned();
    state.cutting = CuttingState::default();
    let rows = instruction_rows(&state).expect("rows");
    assert!(rows[3].done);
}

// ---- removing marks ---------------------------------------------------------------------

/// The names of the files in the progress folder of `state`, sorted.
fn progress_file_names(state: &AppState) -> Vec<String> {
    let dir = progress_dir(&state.platform().app_dirs().files);
    let mut names = std::fs::read_dir(dir).map_or_default(|entries| {
        entries
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<String>>()
    });
    names.sort();
    names
}

#[test]
fn reset_clears_marks_that_are_only_changed_ones() {
    let mut state = unsolved_template();
    state.document.metadata.id = "00000000-0000-4000-8000-0000000000bb".to_owned();
    solve_now(&mut state);
    let before = plan(&state).expect("plan");
    let step = before
        .steps
        .iter()
        .find(|step| step.tier == TierRef::Flat(CROWN))
        .expect("the crown step");
    sync_progress(&state);
    state.cutting.progress.set_done(step, true);
    set_angle_from_text(&mut state, CROWN, "33").expect("edit");
    solve_now(&mut state);
    let standing = summary(&state).expect("summary");
    assert_eq!((standing.done, standing.changed), (0, 1));
    assert!(
        state.cutting.progress.has_marks(),
        "a mark whose step changed is still stored"
    );
    assert_eq!(progress_file_names(&state).len(), 1);

    state.cutting.progress.reset();

    assert!(!state.cutting.progress.has_marks());
    assert_eq!(progress_file_names(&state), [] as [String; 0]);
    assert_eq!(summary(&state).expect("summary").changed, 0);
}

#[test]
fn reset_also_removes_the_file_the_marks_were_adopted_from() {
    let mut state = solved_template();
    let steps = plan(&state).expect("plan").steps.clone();
    sync_progress(&state);
    state.cutting.progress.set_done(&steps[3], true);
    assert_eq!(progress_file_names(&state).len(), 1, "the text-keyed file");

    // The first save stamps an id; the text (and so the legacy key) is unchanged.
    state.document.metadata.id = "00000000-0000-4000-8000-0000000000cc".to_owned();
    state.cutting = CuttingState::default();
    sync_progress(&state);
    assert!(
        state.cutting.progress.has_marks(),
        "the marks of the text key are adopted"
    );
    state.cutting.progress.set_done(&steps[4], true);
    assert_eq!(
        progress_file_names(&state).len(),
        2,
        "the id file joins the text file"
    );

    state.cutting.progress.reset();

    let left = progress_file_names(&state);
    assert!(left.is_empty(), "left behind: {left:?}");
    // A restart does not read the old marks back.
    state.cutting = CuttingState::default();
    assert_eq!(summary(&state).expect("summary").done, 0);
    assert!(!state.cutting.progress.has_marks());
}

#[test]
fn delete_all_removes_every_designs_marks_and_the_folder() {
    let state = solved_template();
    let steps = plan(&state).expect("plan").steps.clone();
    sync_progress(&state);
    state.cutting.progress.set_done(&steps[0], true);
    let dir = progress_dir(&state.platform().app_dirs().files);
    // Another design's marks, and a temp file a crash left beside them.
    std::fs::write(
        dir.join("id-another.json"),
        r#"{"version":1,"marks":{"k":"s"}}"#,
    )
    .expect("writes");
    std::fs::write(dir.join("id-another.json.tmp"), "{").expect("writes");
    assert_eq!(stored_progress_count(&state), 2);

    assert_eq!(delete_all_progress(&state), 2);

    assert_eq!(stored_progress_count(&state), 0);
    assert!(!dir.exists(), "the folder goes with its last file");
    assert!(!state.cutting.progress.has_marks());
    assert_eq!(state.cutting.progress.done_count(&steps), 0);

    // Marking a step again starts the folder anew.
    state.cutting.progress.set_done(&steps[1], true);
    assert_eq!(stored_progress_count(&state), 1);
    assert!(state.cutting.progress.is_done(&steps[1]));
}

#[test]
fn deleting_all_progress_with_none_stored_is_fine() {
    let state = unsolved_template();
    assert_eq!(stored_progress_count(&state), 0);
    assert_eq!(delete_all_progress(&state), 0);
}

#[test]
fn the_file_names_of_a_design_are_its_id_key_and_its_text_key() {
    let mut state = unsolved_template();
    let design = &state.session.design;
    let plain = progress_file_stems("", design);
    assert_eq!(plain.len(), 1);
    assert!(
        plain[0].starts_with("sha-") && plain[0].len() == "sha-".len() + 64,
        "{plain:?}"
    );
    let with_id = progress_file_stems(" 8f2c-AA01 ", design);
    assert_eq!(with_id, ["id-8f2c-AA01", plain[0].as_str()]);

    // They are the names the open design's own marks are filed under.
    assert_eq!(super::key::progress_keys(&state).into_stems(), plain);
    state.document.metadata.id = "8f2c-AA01".to_owned();
    assert_eq!(super::key::progress_keys(&state).into_stems(), with_id);
}

/// Fails when naming the open design's done-mark files after a save solves
/// the variant's compatibility color again, as a key written without the document's memo does.
#[test]
fn naming_the_open_designs_progress_files_after_a_save_solves_nothing_more() {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };
    use pleochroma_cut_core::material::VariantChoice;

    let mut state = unsolved_template();
    let material = &mut state.session.design.material;
    material.name = Some("Sapphire".to_owned());
    *material = material.clone().with_color_variant(Some(VariantChoice {
        key: "user.progress".to_owned(),
        label: "Progress Test".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(580.0, 40.0, 0.4)],
            vec![AbsorptionBand::new(450.0, 30.0, 0.1)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.5,
    }));

    crate::document::save_bytes(&mut state).expect("saves");
    assert_eq!(state.document.compat_color.solves(), 1);

    // The save gave the document an id, so both names are asked for.
    let stems = super::key::progress_keys(&state).into_stems();
    assert_eq!(stems.len(), 2, "{stems:?}");
    sync_progress(&state);
    assert_eq!(state.document.compat_color.solves(), 1);
}

#[test]
fn removing_progress_files_names_them_and_ignores_missing_ones() {
    let state = unsolved_template();
    let files = state.platform().app_dirs().files.clone();
    let dir = progress_dir(&files);
    std::fs::create_dir_all(&dir).expect("creates");
    std::fs::write(dir.join("id-a.json"), "{}").expect("writes");
    std::fs::write(dir.join("id-b.json"), "{}").expect("writes");

    remove_progress_files(&files, &["id-a".to_owned(), "id-missing".to_owned()]);

    assert_eq!(progress_file_names(&state), ["id-b.json"]);
}

// ---- the sheet and the picture ----------------------------------------------------------

#[test]
fn the_sheet_names_the_design_and_every_tier_code() {
    let state = solved_template();
    let html = cutting_sheet_html(&state, "October 2026").expect("sheet");
    assert!(html.contains("Test Stone"));
    for step in &plan(&state).expect("plan").steps {
        assert!(html.contains(&step.code), "the sheet lacks {}", step.code);
    }
}

/// The sheet says how the rough must sit once (one Orientation block). A stone that keeps its
/// material's own axis has no block at all.
#[test]
fn the_sheet_has_one_orientation_block_for_a_stone_with_an_axis() {
    let mut state = unsolved_template();
    state.session.design.material.name = Some("Sapphire".to_owned());
    solve_now(&mut state);
    let plain = cutting_sheet_html(&state, "October 2026").expect("sheet");
    assert!(!plain.contains("Orient the rough"));

    state.session.design.render_effects = pleochroma_cut_core::StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 40.0,
        c_axis_azimuth_deg: 90.0,
        ..pleochroma_cut_core::StoneRenderEffects::default()
    };
    let html = cutting_sheet_html(&state, "October 2026").expect("sheet");
    assert_eq!(
        html.matches("Orient the rough so the crystal axis").count(),
        1
    );
    assert_eq!(html.matches("<h2>Orientation</h2>").count(), 1);
}

/// A custom material whose stored default is "Set, tilt 0" has the same baked axes as a plain
/// one, so the sheet and the Cutting Mode plan print its Orientation only through the stored
/// default.
#[test]
fn a_custom_materials_stored_default_prints_the_orientation_block() {
    use pleochroma::optics::materials::{GemMaterial, OpticalCharacter};
    use pleochroma_formats::native::CustomMaterialSnapshot;

    let mut state = unsolved_template();
    state.session.design.material.name = Some("Zorbium".to_owned());
    let mut material = GemMaterial::new_custom("Zorbium", 1.76, 0.02, 0.008, [0.0; 3]);
    material.optical_character = OpticalCharacter::UniaxialNegative;
    let plain = || CustomMaterialSnapshot::new(1.76, 0.02, 0.008, None, "trigonal", "uniaxial");
    state
        .props
        .register_custom(material.clone(), Some(plain()))
        .expect("registers");
    solve_now(&mut state);
    let without = cutting_sheet_html(&state, "October 2026").expect("sheet");
    assert!(!without.contains("<h2>Orientation</h2>"));
    assert!(plan(&state).expect("plan").orientation.is_none());

    state
        .props
        .register_custom(
            material,
            Some(plain().with_default_orientation(Some(0.0), Some(0.0), None)),
        )
        .expect("registers again");
    state.cutting.plan_cache.borrow_mut().take();
    let with = cutting_sheet_html(&state, "October 2026").expect("sheet");
    assert_eq!(with.matches("<h2>Orientation</h2>").count(), 1);
    assert!(plan(&state).expect("plan").orientation.is_some());
}

#[test]
fn the_diagram_is_a_png() {
    let state = solved_template();
    let png = diagram_png(&state).expect("diagram");
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
}

/// The `ToUnicode` maps of the PDF in file order (font 0, then font 1): glyph id to text.
fn pdf_cmaps(view: &str) -> Vec<std::collections::BTreeMap<u16, String>> {
    let mut maps = Vec::new();
    let mut inside = false;
    for line in view.lines().map(str::trim) {
        if line.ends_with("beginbfchar") {
            maps.push(std::collections::BTreeMap::new());
            inside = true;
        } else if line == "endbfchar" {
            inside = false;
        } else if inside {
            let mut parts = line.split_whitespace();
            let (Some(glyph), Some(units)) = (parts.next(), parts.next()) else {
                continue;
            };
            let glyph = u16::from_str_radix(glyph.trim_matches(['<', '>']), 16).expect("an id");
            let units: Vec<u16> = units
                .trim_matches(['<', '>'])
                .as_bytes()
                .chunks(4)
                .map(|hex| u16::from_str_radix(std::str::from_utf8(hex).expect("hex"), 16))
                .collect::<Result<_, _>>()
                .expect("hex");
            maps.last_mut()
                .expect("a map")
                .insert(glyph, String::from_utf16(&units).expect("UTF-16"));
        }
    }
    maps
}

/// The bytes of the hex or literal PDF strings inside one `TJ` array.
fn tj_string_bytes(array: &[u8]) -> Vec<u8> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < array.len() {
        match array[at] {
            b'<' => {
                let end = at + array[at..].iter().position(|&b| b == b'>').expect("closed");
                let digits: Vec<u8> = array[at + 1..end]
                    .iter()
                    .filter_map(|&b| char::from(b).to_digit(16))
                    .map(|d| u8::try_from(d).expect("a nibble"))
                    .collect();
                out.extend(
                    digits
                        .chunks(2)
                        .map(|p| (p[0] << 4) | p.get(1).copied().unwrap_or(0)),
                );
                at = end + 1;
            }
            b'(' => {
                let (bytes, used) = literal_string(&array[at..]);
                out.extend(bytes);
                at += used;
            }
            _ => at += 1,
        }
    }
    out
}

/// The value of the literal PDF string that starts `src` (PDF 32000-1 7.3.4.2) and how many
/// bytes of `src` it takes up: balanced parentheses, the escapes `\n \r \t \b \f \( \) \\`, one
/// to three octal digits, a backslash before an end of line continues the line, and an end of
/// line inside the string reads as `\n`. pdf-writer writes glyph id bytes 0x08 to 0x0D with the
/// named escapes, so a reader that knows only octal loses those glyphs.
fn literal_string(src: &[u8]) -> (Vec<u8>, usize) {
    let (mut out, mut depth, mut at) = (Vec::new(), 1, 1);
    while depth > 0 {
        let byte = *src.get(at).expect("a closed string");
        at += 1;
        match byte {
            b'\\' => {
                let escaped = *src.get(at).expect("an escape");
                at += 1;
                match escaped {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0C),
                    b'0'..=b'7' => {
                        let mut value = u32::from(escaped - b'0');
                        for _ in 0..2 {
                            match src.get(at) {
                                Some(&digit @ b'0'..=b'7') => {
                                    value = value * 8 + u32::from(digit - b'0');
                                    at += 1;
                                }
                                _ => break,
                            }
                        }
                        out.push(u8::try_from(value & 0xFF).expect("a byte"));
                    }
                    b'\r' => {
                        if src.get(at) == Some(&b'\n') {
                            at += 1;
                        }
                    }
                    b'\n' => {}
                    other => out.push(other),
                }
            }
            b'(' => {
                depth += 1;
                out.push(byte);
            }
            b')' => {
                depth -= 1;
                if depth > 0 {
                    out.push(byte);
                }
            }
            b'\r' => {
                if src.get(at) == Some(&b'\n') {
                    at += 1;
                }
                out.push(b'\n');
            }
            other => out.push(other),
        }
    }
    (out, at)
}

/// The literal string reader decodes the named escapes, octal escapes and nested parentheses
/// (the glyph ids 0x08 to 0x0D of the sheet's fonts are written as `\b \t \n \f \r`).
#[test]
fn the_literal_string_reader_decodes_every_escape() {
    let (bytes, used) = literal_string(br"(\000\b\t\n\f\r\(\)\\\101(x)\0)tail");
    assert_eq!(
        bytes,
        [
            0, 0x08, b'\t', b'\n', 0x0C, b'\r', b'(', b')', b'\\', b'A', b'(', b'x', b')', 0
        ]
    );
    assert_eq!(used, 31);
}

/// Every text the PDF prints: the glyph ids of its `TJ` arrays read back through the fonts'
/// `ToUnicode` maps (the text is embedded subset glyphs, not ASCII strings).
fn pdf_printed_texts(pdf: &[u8]) -> Vec<String> {
    // One char per byte, so that string bytes above 0x7F survive the text view.
    let view: String = pdf.iter().map(|&byte| char::from(byte)).collect();
    let maps = pdf_cmaps(&view);
    assert_eq!(maps.len(), 2, "two embedded fonts");
    let mut font = 0;
    let mut texts = Vec::new();
    for line in view.lines().map(str::trim) {
        if line.ends_with(" Tf") && line.starts_with("/F") {
            font = usize::from(line.starts_with("/F2"));
        } else if line.ends_with("TJ") && line.starts_with('[') {
            let inner: Vec<u8> = line.chars().filter_map(|c| u8::try_from(c).ok()).collect();
            let bytes = tj_string_bytes(&inner);
            texts.push(
                bytes
                    .chunks(2)
                    .filter(|id| id.len() == 2)
                    .filter_map(|id| maps[font].get(&u16::from_be_bytes([id[0], id[1]])))
                    .map(String::as_str)
                    .collect(),
            );
        }
    }
    texts
}

/// The sheet is also a PDF, and needs a solve like the HTML sheet.
#[test]
fn the_sheet_is_also_a_pdf() {
    let state = solved_template();
    let pdf = cutting_sheet_pdf(&state, "October 2026").expect("sheet");
    assert!(pdf.bytes.starts_with(b"%PDF-"));
    assert_eq!(pdf.missing_characters, [] as [char; 0]);
    assert_eq!(pdf.notice(), None);
    let texts = pdf_printed_texts(&pdf.bytes);
    assert!(
        texts.iter().any(|text| text.contains("Test Stone")),
        "the design name is printed: {texts:?}"
    );
    assert_eq!(
        cutting_sheet_pdf(&unsolved_template(), ""),
        Err(CutError::NotSolved)
    );
}

#[test]
fn the_mobile_pdf_reports_a_missing_title_character() {
    let mut state = unsolved_template();
    state.session.design.meta.headers = vec!["A漢B".to_owned()];
    solve_now(&mut state);

    let pdf = cutting_sheet_pdf(&state, "October 2026").expect("sheet");
    assert!(pdf.bytes.starts_with(b"%PDF-"));
    assert_eq!(pdf.missing_characters, ['漢']);
    let notice = pdf.notice().expect("a notice for the missing character");
    assert!(notice.contains('漢'), "{notice}");
}

/// A failure of the sheet reaches the mobile caller as an error with the sheet's own sentence,
/// for the PDF and for the HTML, and is not lost or turned into an empty file. Fails when the
/// error of the PDF export is dropped or replaced by a generic text.
#[test]
fn a_sheet_failure_reaches_the_caller_with_its_sentence() {
    let state = solved_template();
    let mut job = sheet_job(&state, "").expect("a solved template");
    let tiers = job.solved.len();
    assert!(tiers > 1);
    job.solved.pop();
    let sentence = pleochroma_cut_core::SolveMismatch {
        expected_tiers: tiers,
        got_tiers: tiers - 1,
    }
    .to_string();
    assert_ne!(sentence, "");
    let pdf = job.pdf().expect_err("a misaligned solve has no sheet");
    assert!(pdf.contains(&sentence), "{pdf}");
    let html = job.html().expect_err("a misaligned solve has no sheet");
    assert!(html.contains(&sentence), "{html}");
}

#[test]
fn the_highlighted_diagram_differs_from_the_plain_one() {
    let state = solved_template();
    let plain = diagram_job(&state, None, 300, 120)
        .expect("job")
        .render()
        .expect("frame");
    let marked = diagram_job(&state, Some(CROWN), 300, 120)
        .expect("job")
        .render()
        .expect("frame");
    assert_eq!((plain.width(), plain.height()), (300, 120));
    assert_eq!(plain.color().len(), 300 * 120 * 4);
    assert_ne!(plain.color(), marked.color());
}

#[test]
fn month_and_year_come_from_the_clock_seconds() {
    assert_eq!(date_text_for(0), "January 1970");
    assert_eq!(date_text_for(951_782_400), "February 2000");
    assert_eq!(date_text_for(951_868_800), "March 2000");
    assert_eq!(date_text_for(1_760_000_000), "October 2025");
    assert_eq!(date_text_for(-1), "December 1969");
    assert_ne!(date_text_now(), "");
}

#[test]
fn file_names_lose_the_characters_a_file_system_refuses() {
    assert_eq!(
        file_name("Round Brilliant", "_cutting_sheet.html"),
        "Round Brilliant_cutting_sheet.html"
    );
    assert_eq!(
        file_name("A/B: \"C\"?", "_diagram.png"),
        "A_B_ _C___diagram.png"
    );
    assert_eq!(file_name("  ", "_diagram.png"), "Design_diagram.png");
    assert_eq!(file_name("..", "_diagram.png"), "Design_diagram.png");
}

#[test]
fn not_solved_reads_as_a_sentence() {
    assert_eq!(
        NotSolved.to_string(),
        "Solve the design to see cutting instructions"
    );
    assert_eq!(CutError::from(NotSolved), CutError::NotSolved);
    assert_eq!(CutError::Failed("x".to_owned()).to_string(), "x");
}
