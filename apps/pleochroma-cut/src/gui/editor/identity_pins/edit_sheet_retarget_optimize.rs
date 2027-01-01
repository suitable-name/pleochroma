//! The pins of the scripted edit sequence, the cutting sheet and diagram bytes, the Retarget
//! proposals and the Optimize result views. They share the fixtures of the parent module.

use super::*;
use pleochroma_solid::preview::test_pins::{PINNED_PLATFORM, report_linux_pin_reached};

mod proposals;
mod sheet_evidence;
use sheet_evidence::{Part, SheetParts};

fn nudge(state: &mut EditorState, index: usize, delta: f64, out: &mut String) {
    let current = state.design.tiers[index].angle_deg;
    let outcome = state.apply_coalescing(
        Edit::RetargetAngles {
            changes: vec![(index, current, current + delta)],
        },
        angle_nudge_coalesce_key(&[index]),
    );
    let _ = writeln!(out, "nudge {outcome:?}");
}

/// The scripted sequence: tiers added, coalescing nudges, undo, redo, mirror and a complete
/// orbit.
///
/// It goes through the same `EditorState` entry points the desktop's callbacks use.
fn scripted_sequence() -> (String, String) {
    let mut log = String::new();
    let mut state = EditorState::fresh();
    let eight = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    for (index, t) in [
        tier("G1", 90.0, &eight, MeetConstraint::ScaleReference(1.0)),
        tier(
            "P1",
            -40.0,
            &eight,
            MeetConstraint::MeetNamed(vec!["G1".to_string()]),
        ),
        tier(
            "C1",
            34.5,
            &[0.0, 12.0, 24.0],
            MeetConstraint::MeetNamed(vec!["G1".to_string()]),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let outcome = state.apply(Edit::AddTier { index, tier: t });
        let _ = writeln!(log, "add {outcome:?}");
    }
    for _ in 0..3 {
        nudge(&mut state, 1, -0.25, &mut log);
    }
    let _ = writeln!(
        log,
        "undo {:?}",
        state.undo().map(|change| change.is_some())
    );
    let _ = writeln!(
        log,
        "redo {:?}",
        state.redo().map(|change| change.is_some())
    );
    let mirrored = state
        .design
        .mirror_indices(2)
        .and_then(|edit| state.apply(edit));
    let _ = writeln!(log, "mirror {mirrored:?}");
    let units = state.design.orbit_units(2);
    let anchors: Vec<f64> = units
        .iter()
        .flatten()
        .filter(|unit| !unit.is_complete())
        .filter_map(|unit| unit.members.first().copied())
        .collect();
    for position in anchors {
        let outcome = state
            .design
            .add_orbit_member(2, position)
            .and_then(|edit| state.apply(edit));
        let _ = writeln!(log, "orbit {position} {outcome:?}");
    }
    let toml = design_to_string(&state.design, None, &DesignExtras::default())
        .unwrap_or_else(|e| e.to_string());
    let generation = state.generation.load(std::sync::atomic::Ordering::Relaxed);
    let _ = writeln!(log, "generation {generation} dirty {}", state.is_dirty());
    let mut depth = 0;
    while matches!(state.undo(), Ok(Some(_))) {
        depth += 1;
    }
    let mut redo_depth = 0;
    while matches!(state.redo(), Ok(Some(_))) {
        redo_depth += 1;
    }
    let replayed = design_to_string(&state.design, None, &DesignExtras::default())
        .unwrap_or_else(|e| e.to_string());
    let _ = writeln!(
        log,
        "depth {depth} redo {redo_depth} replay_equal {}",
        replayed == toml
    );
    (toml, log)
}

#[test]
fn scripted_edit_sequence_is_pinned() {
    let (toml, log) = scripted_sequence();
    assert_eq!(
        (
            fnv1a(toml.as_bytes()),
            toml.len(),
            fnv1a(log.as_bytes()),
            log.as_str()
        ),
        (
            // The pinned text is the `.psdd` design file (`design_to_string`), whose header is
            // `format = "pleochroma-design"`.
            10_873_386_827_430_338_000,
            945,
            6_969_999_423_672_735_711,
            "add Ok(())\nadd Ok(())\nadd Ok(())\nnudge Ok(())\nnudge Ok(())\nnudge Ok(())\n\
             undo Ok(true)\nredo Ok(true)\nmirror Ok(())\norbit -0 Ok(())\n\
             generation 10 dirty true\ndepth 6 redo 6 replay_equal true\n"
        )
    );
}

/// The parts of the cutting sheets and diagram PNGs of fixtures 0, 1 and 2, as x86_64 Linux
/// with glibc writes them.
///
/// The text, the fonts, the number of drawn elements and the size of the pictures do not go
/// through the platform math library, so every platform writes the same. The drawn coordinates
/// and the pixels follow the facet normals and the diagram layout, which do go through it: a
/// last-digit difference can move a pixel or a label. The font is the same compiled-in Noto
/// Sans on every platform, subset and shaped by Rust code.
///
/// When the sheet changes on purpose, the failing test prints the values to write here.
const SHEETS: [SheetParts; 3] = [
    SheetParts {
        text: Part {
            len: 12_436,
            hash: 13_339_888_073_341_112_289,
        },
        fonts: [
            Part {
                len: 139_740,
                hash: 11_885_525_587_811_334_723,
            },
            Part {
                len: 138_848,
                hash: 12_686_723_382_367_374_689,
            },
        ],
        drawings: [
            Part {
                len: 10_850,
                hash: 10_724_448_816_169_085_878,
            },
            Part {
                len: 3341,
                hash: 5_572_848_286_850_678_011,
            },
            Part {
                len: 3333,
                hash: 14_619_213_071_605_398_955,
            },
            Part {
                len: 9341,
                hash: 1_719_323_808_830_631_720,
            },
        ],
        drawing_marks: [51, 11, 11, 43],
        pictures: [
            Part {
                len: 257_374,
                hash: 16_673_376_120_468_840_876,
            },
            Part {
                len: 181_200,
                hash: 11_396_295_774_167_579_109,
            },
            Part {
                len: 187_633,
                hash: 12_741_570_214_492_490_132,
            },
            Part {
                len: 206_568,
                hash: 8_312_388_791_088_659_699,
            },
        ],
        diagram: Part {
            len: 240_388,
            hash: 11_950_576_504_041_162_860,
        },
    },
    SheetParts {
        text: Part {
            len: 12_650,
            hash: 791_213_050_241_833_743,
        },
        fonts: [
            Part {
                len: 139_400,
                hash: 11_944_032_548_152_090_073,
            },
            Part {
                len: 138_512,
                hash: 15_879_987_529_944_745_363,
            },
        ],
        drawings: [
            Part {
                len: 10_850,
                hash: 10_724_448_816_169_085_878,
            },
            Part {
                len: 3341,
                hash: 7_408_626_742_933_456_196,
            },
            Part {
                len: 3333,
                hash: 15_482_440_166_078_527_119,
            },
            Part {
                len: 9342,
                hash: 7_400_758_189_942_614_014,
            },
        ],
        drawing_marks: [51, 11, 11, 43],
        pictures: [
            Part {
                len: 257_374,
                hash: 16_673_376_120_468_840_876,
            },
            Part {
                len: 174_762,
                hash: 3_945_768_733_615_347_636,
            },
            Part {
                len: 182_095,
                hash: 17_608_275_377_626_709_750,
            },
            Part {
                len: 201_282,
                hash: 9_186_907_217_638_504_766,
            },
        ],
        diagram: Part {
            len: 237_017,
            hash: 11_443_130_040_507_932_651,
        },
    },
    SheetParts {
        text: Part {
            len: 12_420,
            hash: 4_745_653_529_151_169_376,
        },
        fonts: [
            Part {
                len: 139_212,
                hash: 7_493_388_965_439_074_800,
            },
            Part {
                len: 138_324,
                hash: 10_032_507_039_244_116_926,
            },
        ],
        drawings: [
            Part {
                len: 10_850,
                hash: 10_724_448_816_169_085_878,
            },
            Part {
                len: 3341,
                hash: 2_730_118_467_644_753_896,
            },
            Part {
                len: 3333,
                hash: 6_719_149_125_093_791_818,
            },
            Part {
                len: 9342,
                hash: 13_206_873_855_583_902_412,
            },
        ],
        drawing_marks: [51, 11, 11, 43],
        pictures: [
            Part {
                len: 257_374,
                hash: 16_673_376_120_468_840_876,
            },
            Part {
                len: 181_039,
                hash: 17_390_216_945_333_683_363,
            },
            Part {
                len: 188_604,
                hash: 9_209_006_616_626_675_399,
            },
            Part {
                len: 212_639,
                hash: 3_562_334_765_282_017_131,
            },
        ],
        diagram: Part {
            len: 244_053,
            hash: 10_240_951_314_765_767_441,
        },
    },
];

#[test]
#[ignore = "over 60 s in the workspace run (2026-11-08); run on request: scripts/run_tests_on_request.sh"]
fn cutting_sheet_and_diagram_bytes_are_pinned() {
    let customs = custom_materials();
    let dir =
        std::env::temp_dir().join(format!("pleochroma-cut-editor-pins-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut got = Vec::new();
    for (i, design) in fixtures().iter().take(3).enumerate() {
        let s = solved(design).expect("templates solve");
        let html = dir.join(format!("sheet{i}.html"));
        write_cutting_sheet_html(design, &s, &html, &customs).unwrap();
        let page = std::fs::read_to_string(&html).unwrap();
        sheet_evidence::assert_sheet_evidence(&page);
        let png = dir.join(format!("diagram{i}.png"));
        write_diagram_png(design, &s, &png).unwrap();
        let diagram = std::fs::read(&png).unwrap();
        sheet_evidence::assert_diagram_evidence(&diagram);
        got.push(sheet_evidence::sheet_parts(&page, &diagram).expect("a sheet comes apart"));
    }
    let verdict = sheet_evidence::sheet_verdict(&got, &SHEETS, PINNED_PLATFORM);
    // The files of a failed run stay, so the differing bytes can be compared.
    if verdict.is_ok() {
        let _ = std::fs::remove_dir_all(&dir);
    } else {
        println!("PIN sheets: the computed files are in {}", dir.display());
        println!(
            "PIN sheets: the computed parts are\n{}",
            sheet_evidence::rust_source(&got)
        );
    }
    assert_eq!(verdict, Ok(()));
    if PINNED_PLATFORM {
        println!("PIN sheets: {} sheet and diagram pairs match x86_64-unknown-linux-gnu", got.len());
        report_linux_pin_reached();
    }
}

fn sample_outcome(cancelled: bool, polish: usize) -> OptimizeOutcome {
    OptimizeOutcome {
        provenance: None,
        before: ObjectiveComponents {
            windowing_pct: 12.5,
            extinction_pct: 8.0,
            tilt_brilliance_pct: 60.0,
        },
        before_score: 20.0,
        before_yield_loss_pct: 30.0,
        after: ObjectiveComponents {
            windowing_pct: 9.25,
            extinction_pct: 11.0,
            tilt_brilliance_pct: 60.0,
        },
        after_score: 15.0,
        after_yield_loss_pct: 31.5,
        evaluations: 42,
        changes: vec![
            AngleChange {
                index: 1,
                from_deg: -40.0,
                to_deg: -41.5,
            },
            AngleChange {
                index: 9,
                from_deg: 30.0,
                to_deg: 31.0,
            },
        ],
        cancelled,
        polish_evaluations: polish,
        polish_improvement: 0.42,
    }
}

#[test]
fn optimize_views_are_pinned() {
    let design = template_design(0);
    let mut dump = String::new();
    for (cancelled, polish) in [(false, 0), (true, 31)] {
        let outcome = sample_outcome(cancelled, polish);
        let _ = writeln!(
            dump,
            "{:?} {} {:?}",
            optimize_result_rows(&outcome),
            optimize_status_text(&outcome),
            optimize_change_rows(&outcome, &design)
        );
        let preview = try_build_optimize_preview_design(&design, &outcome);
        assert!(
            preview.is_err(),
            "uncertified sample changes cannot be previewed"
        );
        let _ = writeln!(dump, "{:?}", preview.map(|d| d.tiers));
    }
    let mut empty = sample_outcome(false, 0);
    empty.changes.clear();
    let _ = writeln!(dump, "{}", optimize_status_text(&empty));
    for (w, e, t, y) in [
        ("1", "2.5", "0", 0.0),
        ("x", "1", "1", 0.4),
        ("1", "-0.5", "1", 0.4),
        ("NaN", "1", "1", 0.0),
    ] {
        // Prints the four weights of the original pin in its Debug shape (the tone fields are
        // left out), so the hash keeps guarding the parser.
        let line = match parse_optimize_weights(w, e, t, y, 0.0, false) {
            Ok(v) => format!(
                "Ok(ObjectiveWeights {{ windowing: {:?}, extinction: {:?}, tilt_brilliance: {:?}, yield_weight: {:?} }})",
                v.windowing, v.extinction, v.tilt_brilliance, v.yield_weight
            ),
            Err(message) => format!("Err({message:?})"),
        };
        let _ = writeln!(dump, "{line}");
    }
    // `optimize_change_rows` shows both angles as magnitudes and the change as the difference
    // of the two magnitudes. The preview is a `Result`: uncertified sample changes are
    // rejected.
    // `optimize_status_text` adds the polish stage's own sentence to the summary of a run whose
    // polish stage ran, and the hash covers it.
    // A refused sample is an error in the change list, with the sentence the preview gives.
    assert_eq!(fnv1a(dump.as_bytes()), 18_360_811_577_798_661_783);
}
