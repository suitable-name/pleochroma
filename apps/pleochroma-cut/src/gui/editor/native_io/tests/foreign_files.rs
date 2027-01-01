//! Tests of the `.gcs` export and the `.gem` / `.gcs` open (apart from `native_io/tests.rs`,
//! which was over the 800-line limit).

use super::{
    super::{
        export::{ScheduleFormat, file_name_for_format, schedule_file_text_with_frosting},
        open_picker::{PickedNative, read_design, read_foreign_design, read_path},
        save_helpers::design_file_text,
    },
    round_brilliant_design,
};
use pleochroma_cut_core::{Design, PreformSpec, native::RiRangeChoice};
use std::path::Path;

// --- Open of a design file ---

/// Open reads the version of the file before its text.
#[test]
fn an_opened_design_file_brings_the_version_it_was_read_in() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("ring.psdd");
    let text = design_file_text(
        &round_brilliant_design(),
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
        false,
    )
    .expect("design text");
    std::fs::write(&path, text).expect("write");

    let Ok(PickedNative::Design { version, .. }) = read_design(&path) else {
        panic!("the design opens");
    };
    let now = crate::publish::FileVersion::read(&path).expect("read");
    assert!(now.is_some());
    assert_eq!(version, now);

    let Err(message) = read_design(folder.path()) else {
        panic!("a folder is no design");
    };
    assert!(message.starts_with("Failed to read "), "{message}");
}

// --- What the reader hands over ---

/// The sentence `read_path` refuses `path` with.
fn refusal(path: &Path) -> String {
    match read_path(path) {
        Ok(_) => panic!("{} must not open", path.display()),
        Err(message) => message,
    }
}

/// Every kind of file is parsed, converted and measured by the reader itself.
#[test]
fn every_kind_of_file_leaves_the_reader_as_a_finished_design() {
    let folder = tempfile::tempdir().expect("folder");
    let design = super::round_brilliant_design();
    let schedule = design.to_asc_schedule().expect("the design solves");
    let asc_text = pleochroma_formats::asc::to_asc_string(&schedule).expect("writes as .asc");
    let gcs_text = pleochroma_formats::gcs::to_gcs_string(&schedule).expect("writes as .gcs");
    let psdd_text = design_file_text(
        &design,
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
        false,
    )
    .expect("design text");
    let write = |path: &Path, text: &str| std::fs::write(path, text).expect("write");
    let (asc, gcs, psdd) = (
        folder.path().join("r.asc"),
        folder.path().join("r.gcs"),
        folder.path().join("r.psdd"),
    );
    write(&asc, &asc_text);
    write(&gcs, &gcs_text);
    write(&psdd, &psdd_text);
    // A folder of its own: the first one may ignore the case of names.
    let other = tempfile::tempdir().expect("folder");
    let capital = other.path().join("R.ASC");
    write(&capital, &asc_text);

    let Ok(PickedNative::AscOnly { loaded, .. }) = read_path(&asc) else {
        panic!("the .asc opens");
    };
    assert_eq!(loaded.design.tiers.len(), 8);
    let Ok(PickedNative::Converted(pick)) = read_path(&gcs) else {
        panic!("the .gcs opens");
    };
    assert_eq!(pick.loaded.design.tiers.len(), 8);
    assert_eq!(pick.asc_file_name, "r.asc");
    assert_eq!(pick.source_path, gcs);
    let Ok(PickedNative::Design { loaded, .. }) = read_path(&psdd) else {
        panic!("the .psdd opens");
    };
    assert_eq!(loaded.design.tiers.len(), 8);
    assert!(matches!(
        read_path(&capital),
        Ok(PickedNative::AscOnly { .. })
    ));
}

/// Every refusal of the reader names the file and why.
#[test]
fn a_file_that_cannot_be_read_says_which_and_why() {
    let folder = tempfile::tempdir().expect("folder");
    for name in ["gone.asc", "gone.psdd", "gone.gcs"] {
        let path = folder.path().join(name);
        let message = refusal(&path);
        assert!(message.starts_with("Failed to read "), "{message}");
        assert!(message.contains(&path.display().to_string()), "{message}");
    }
    let file = |name: &str, bytes: &[u8]| {
        let path = folder.path().join(name);
        std::fs::write(&path, bytes).expect("write");
        path
    };
    let asc = file("x.asc", b"not a schedule");
    let message = refusal(&asc);
    assert!(
        message.starts_with(&format!("Cannot open '{}': ", asc.display())),
        "{message}"
    );
    let message = refusal(&file("x.gem", &[0_u8; 5]));
    assert!(message.contains("not a readable .gem file"), "{message}");
    let psdd = file("x.psdd", b"hello = 1\n");
    assert_eq!(
        refusal(&psdd),
        format!(
            "Cannot open '{}': it is not a Pleochroma design file.",
            psdd.display()
        )
    );
    let newer = design_file_text(
        &round_brilliant_design(),
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
        false,
    )
    .expect("design text")
    .replacen("version = 1", "version = 99", 1);
    let message = refusal(&file("y.psdd", newer.as_bytes()));
    assert!(message.contains("newer version"), "{message}");
    assert!(message.contains("99"), "{message}");
}

/// The frosting and the range a `.gcs` states are on the design the reader hands over.
#[test]
fn a_gcs_brings_its_frosting_and_its_range() {
    use pleochroma_formats::gcs::{GcsTierFrosting, to_gcs_string_with_ri_range};
    let schedule = standard_round_brilliant_schedule();
    let folder = tempfile::tempdir().expect("folder");
    let open = |name: &str, frosting: &[(usize, GcsTierFrosting)], range| {
        let path = folder.path().join(name);
        let text =
            to_gcs_string_with_ri_range(&schedule, frosting, range).expect("writes as .gcs");
        std::fs::write(&path, text).expect("write");
        read_foreign_design(&path).expect("opens")
    };
    let stated = RiRangeChoice::Designer {
        low: 1.7,
        high: Some(2.15),
    };

    let ranged = open("ranged.gcs", &[], stated);
    match ranged.loaded.metadata.ri_range_choice() {
        RiRangeChoice::Designer { low, high } => {
            assert!((low - 1.7).abs() < 1e-6, "{low}");
            assert!(high.is_some_and(|high| (high - 2.15).abs() < 1e-6), "{high:?}");
        }
        other => panic!("the stated range must reach the design, got {other:?}"),
    }
    assert_eq!(ranged.loaded.design.gcs_frosting_spec(), [] as [(usize, pleochroma_formats::gcs::GcsTierFrosting); 0]);

    let plain = open("plain.gcs", &[], RiRangeChoice::Off);
    assert_eq!(plain.loaded.metadata.ri_range_choice(), RiRangeChoice::Off);
    assert_eq!(plain.loaded.design.gcs_frosting_spec(), [] as [(usize, pleochroma_formats::gcs::GcsTierFrosting); 0]);

    let frosted = open(
        "frosted.gcs",
        &[(0, GcsTierFrosting::Whole)],
        RiRangeChoice::Off,
    );
    assert_ne!(frosted.loaded.design.gcs_frosting_spec(), [] as [(usize, pleochroma_formats::gcs::GcsTierFrosting); 0]);
}

// --- .gcs export and .gem/.gcs open ---

/// The standard round brilliant's cutting instructions, from the first New
/// Design template, as `Design::to_asc_schedule` builds them for the exports.
fn standard_round_brilliant_schedule() -> pleochroma_formats::asc::AscSchedule {
    let spec = pleochroma_cut_core::templates::TEMPLATES
        .first()
        .expect("TEMPLATES is non-empty");
    assert_eq!(spec.name, "Standard Round Brilliant");
    let design = Design::new(
        PreformSpec::cylinder(spec.gear_teeth.unsigned_abs() as usize, 1.5, 1.0, 1.5),
        spec.schedule_meta(),
        spec.tiers(),
    );
    design
        .to_asc_schedule()
        .expect("the standard round brilliant solves")
}

/// "Export as Gem Cut Studio (.gcs)..." writes text the `.gcs` reader parses
/// back with every tier of the schedule the `.asc` export would have written.
#[test]
fn gcs_export_of_the_standard_round_brilliant_parses_back_with_the_same_tier_count() {
    let schedule = standard_round_brilliant_schedule();
    let text =
        schedule_file_text_with_frosting(&schedule, ScheduleFormat::Gcs, &[], RiRangeChoice::Off)
            .expect("the .gcs writer accepts it");
    let parsed = pleochroma_formats::gcs::parse_gcs_bytes(text.as_bytes())
        .expect("the exported .gcs parses back");
    assert_eq!(parsed.tiers.len(), schedule.tiers.len());
    let asc =
        schedule_file_text_with_frosting(&schedule, ScheduleFormat::Asc, &[], RiRangeChoice::Off)
            .expect("the .asc writer accepts it");
    assert!(asc.starts_with("GemCad"), "{asc}");
}

/// The `.gcs` export's save dialog proposes the design's own name with a `.gcs`
/// extension.
#[test]
fn export_file_name_takes_the_format_extension() {
    assert_eq!(
        file_name_for_format("round.asc", ScheduleFormat::Gcs),
        "round.gcs"
    );
    assert_eq!(
        file_name_for_format("edited_design.asc", ScheduleFormat::Asc),
        "edited_design.asc"
    );
    assert_eq!(
        file_name_for_format("plain", ScheduleFormat::Gcs),
        "plain.gcs"
    );
    for (name, format, proposed) in [
        ("ring v1.5", ScheduleFormat::Gcs, "ring v1.5.gcs"),
        ("round.ASC", ScheduleFormat::Gcs, "round.gcs"),
        ("round.asc.asc", ScheduleFormat::Asc, "round.asc.asc"),
        ("round.gcs", ScheduleFormat::Asc, "round.gcs.asc"),
    ] {
        assert_eq!(file_name_for_format(name, format), proposed, "{name}");
    }
}

/// Open... converts a picked `.gcs` to `.asc` cutting instructions recorded under
/// `<stem>.asc`, which is what the editor's bare-`.asc` path then loads.
#[test]
fn open_reads_a_gcs_file_as_asc_cutting_instructions() {
    let schedule = standard_round_brilliant_schedule();
    let gcs = pleochroma_formats::gcs::to_gcs_string(&schedule).expect("writes as .gcs");
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("round.gcs");
    std::fs::write(&path, gcs).expect("write round.gcs");

    let picked = read_foreign_design(&path).expect("a written .gcs opens");
    assert_eq!(picked.source_path, path);
    assert_eq!(picked.asc_file_name, "round.asc");
    assert_eq!(picked.loaded.design.tiers.len(), schedule.tiers.len());
    assert_eq!(picked.loaded.asc_filename.as_deref(), Some("round.asc"));
}

/// A `.gcs` that states an RI range opens with that range (the choice "From File"); a `.gcs`
/// without one opens with Off.
#[test]
fn open_carries_the_ri_range_a_gcs_states() {
    let schedule = standard_round_brilliant_schedule();
    let stated = RiRangeChoice::Designer {
        low: 1.7,
        high: Some(2.15),
    };
    let dir = tempfile::tempdir().expect("temporary directory");
    let with_range = pleochroma_formats::gcs::to_gcs_string_with_ri_range(&schedule, &[], stated)
        .expect("writes as .gcs");
    let path = dir.path().join("ranged.gcs");
    std::fs::write(&path, with_range).expect("write ranged.gcs");
    let picked = read_foreign_design(&path).expect("a ranged .gcs opens");
    match picked.loaded.metadata.ri_range_choice() {
        RiRangeChoice::Designer { low, high } => {
            assert!((low - 1.7).abs() < 1e-6, "{low}");
            assert!(
                high.is_some_and(|high| (high - 2.15).abs() < 1e-6),
                "{high:?}"
            );
        }
        other => panic!("the stated range must reach the open, got {other:?}"),
    }

    let plain = pleochroma_formats::gcs::to_gcs_string(&schedule).expect("writes as .gcs");
    let plain_path = dir.path().join("plain.gcs");
    std::fs::write(&plain_path, plain).expect("write plain.gcs");
    let picked = read_foreign_design(&plain_path).expect("a plain .gcs opens");
    assert_eq!(picked.loaded.metadata.ri_range_choice(), RiRangeChoice::Off);
}

/// A `.gem` has no place for a range, so it opens with Off.
#[test]
fn open_carries_no_ri_range_for_a_gem() {
    use crate::gui::library::local::test_gem::{SYNTHETIC_GEM_TIERS, encode_gem};
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("synthetic.gem");
    std::fs::write(&path, encode_gem(SYNTHETIC_GEM_TIERS, 96, "x")).expect("write");
    let picked = read_foreign_design(&path).expect("a .gem opens");
    assert_eq!(picked.loaded.metadata.ri_range_choice(), RiRangeChoice::Off);
}

/// A `.gcs` export states a designer's range and nothing else: Off and the Pleochroma estimate
/// write the text a design without a range always got, and a `.asc` never carries a range.
#[test]
fn gcs_export_writes_the_ri_range_for_the_designer_choice_only() {
    let schedule = standard_round_brilliant_schedule();
    let write = |format, choice| {
        schedule_file_text_with_frosting(&schedule, format, &[], choice).expect("writable")
    };
    let plain = write(ScheduleFormat::Gcs, RiRangeChoice::Off);
    assert_eq!(
        write(ScheduleFormat::Gcs, RiRangeChoice::Estimate),
        plain,
        "an estimate is never written into a file"
    );
    let designer = RiRangeChoice::Designer {
        low: 1.63,
        high: None,
    };
    let ranged = write(ScheduleFormat::Gcs, designer);
    assert_ne!(ranged, plain, "the designer's range is written");
    let reopened = pleochroma_formats::gcs::parse_gcs_bytes(ranged.as_bytes()).expect("parses");
    match pleochroma_formats::gcs::gcs_ri_range_choice(&reopened) {
        RiRangeChoice::Designer { low, high } => {
            assert!((low - 1.63).abs() < 1e-6, "{low}");
            assert_eq!(high, None);
        }
        other => panic!("the range must read back, got {other:?}"),
    }
    assert_eq!(
        write(ScheduleFormat::Asc, designer),
        write(ScheduleFormat::Asc, RiRangeChoice::Off),
        "a .asc has no place for a range"
    );
}

/// A corrupt `.gem` picked in Open... is a readable error, never a panic.
#[test]
fn open_rejects_a_corrupt_gem_with_the_readers_message() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("broken.gem");
    std::fs::write(&path, [0_u8; 5]).expect("write broken.gem");

    let Err(message) = read_foreign_design(&path) else {
        panic!("a 5-byte .gem must not open");
    };
    assert!(message.contains("not a readable .gem file"), "{message}");
}
