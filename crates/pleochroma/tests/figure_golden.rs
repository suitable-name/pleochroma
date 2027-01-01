//! The figure golden: its native reader and writer, the tests of its comparator and the
//! diagnostic sweep of the pavilion angle.
//!
//! The record is `tests/data/figure_golden.json`. The browser build and the Android test run the
//! same comparison from the same record (see the crate `pleochroma-figure-golden`). To record
//! it, run the writer once; it refuses without `PLEOCHROMA_WRITE_FIGURE_GOLDEN=1`:
//!
//! ```text
//! PLEOCHROMA_WRITE_FIGURE_GOLDEN=1 cargo test -p pleochroma --profile quick-release --test figure_golden -- --ignored --exact write_figure_golden --nocapture
//! ```
//!
//! The writer reads three of the project's own designs from `designs/` at the root of the
//! workspace; the reader needs neither them nor a design library.

mod figure_golden_support;

use std::fs;

use figure_golden_support::{golden_path, write_golden_if_enabled};
use pleochroma::geometry::StandardGemCuts;
use pleochroma_figure_golden::{
    compare::{Comparison, compare},
    driver::{RECORDED, parse, verify},
    evidence::{control_evidence, run_evidence},
    pavilion::{
        CULET, FROM_DEG, PAVILION_MAINS, REFERENCE_RANGE_DEG, STEP_DEG, TO_DEG, angles, maximum,
        round_brilliant_with_pavilion, sweep,
    },
    schema::{
        AZIMUTHS_DEG, Design, FIGURES, Figure, Golden, Inputs, Kind, Material, Reading, TILTS_DEG,
        TiltPoint, require_cases, validate,
    },
};

/// The figures of the six recorded stones, measured by this build, are within
/// the bounds of the record. Fails without a record, with the sentence that says how to write
/// it, and for a field beyond its bound.
#[test]
fn figures_match_the_golden_file() {
    match verify(RECORDED) {
        Ok(report) => println!("{report}"),
        Err(report) => panic!("{report}"),
    }
}


/// Saves the complete comparison to stdout when selected explicitly for target evidence.
#[test]
#[ignore = "capture the full per-case evidence on the selected target"]
fn figure_golden_evidence() {
    let report = run_evidence(RECORDED).expect("the embedded golden is valid");
    println!("figure-golden-evidence {}", serde_json::to_string(&report).expect("encode the evidence"));
    assert!(report.passes(), "the evidence contains a failed or missing observation");
}

macro_rules! control {
    ($name:ident, $id:literal) => {
        #[test]
        fn $name() {
            let evidence = control_evidence(RECORDED, $id).expect("exactly the named field fails");
            println!("figure-golden-control {}", serde_json::to_string(&evidence).expect("encode the control"));
        }
    };
}

control!(figure_golden_control_plate, "plate");
control!(figure_golden_control_roof, "roof");
control!(figure_golden_control_pentalume_sapphire, "pentalume_sapphire");
control!(figure_golden_control_peridot_trefoil, "peridot_trefoil");
control!(figure_golden_control_emerald_estuary, "emerald_estuary");
control!(figure_golden_control_round_brilliant_zircon, "round_brilliant_zircon");

/// Writes the record from this build's figures when `PLEOCHROMA_WRITE_FIGURE_GOLDEN` is `1`.
#[test]
#[ignore = "writes tests/data/figure_golden.json; needs PLEOCHROMA_WRITE_FIGURE_GOLDEN=1"]
fn write_figure_golden() {
    write_golden_if_enabled(
        std::env::var("PLEOCHROMA_WRITE_FIGURE_GOLDEN")
            .ok()
            .as_deref(),
        &golden_path(),
    );
}

/// The writer writes nothing without the opt-in value `1`. Fails when another
/// value opts in.
#[test]
fn the_writer_writes_only_when_opted_in() {
    let target = std::env::temp_dir().join(format!(
        "pleochroma_figure_golden_writer_{}.json",
        std::process::id()
    ));
    let _ = fs::remove_file(&target);
    for opt_in in [None, Some(""), Some("0"), Some("true"), Some("1 ")] {
        assert!(!write_golden_if_enabled(opt_in, &target), "{opt_in:?}");
        assert!(!target.exists(), "{opt_in:?} wrote the file");
    }
}

/// An empty record fails the reader with the sentence that says how to write
/// it, and never passes as nothing to compare.
#[test]
fn a_missing_golden_fails_the_reader() {
    for text in ["", "  \n"] {
        let error = verify(text).expect_err("nothing recorded");
        assert!(
            error.contains("PLEOCHROMA_WRITE_FIGURE_GOLDEN=1"),
            "{error}"
        );
        assert!(error.contains("write_figure_golden"), "{error}");
    }
    assert!(parse("{").expect_err("no record").contains("does not read"));
}

/// The cells of the made-up view of 4 x 4: four all red, four all green, eight off the stone.
fn made_up_cells() -> Vec<Option<[f32; 5]>> {
    let red = Some([1.0, 0.0, 0.0, 0.0, 0.0]);
    let green = Some([0.0, 1.0, 0.0, 0.0, 0.0]);
    let mut cells = vec![red; 4];
    cells.extend([green; 4]);
    cells.extend([None; 8]);
    cells
}

/// A made-up stone: 8 cells, so two cells are 25 percent. Every energy figure is 40, every area
/// figure 25, every score 30 and Doubling 1.
fn made_up_design(id: &str) -> Design {
    let figures = FIGURES
        .iter()
        .map(|&(name, kind)| Figure {
            name: name.to_owned(),
            unit: kind.unit().to_owned(),
            value: match kind {
                Kind::Energy => 40.0,
                Kind::Area => 25.0,
                Kind::Score => 30.0,
                Kind::Arcmin => 1.0,
            },
        })
        .collect();
    let tilt = AZIMUTHS_DEG
        .iter()
        .flat_map(|&azimuth_deg| {
            TILTS_DEG.iter().map(move |&tilt_deg| TiltPoint {
                azimuth_deg,
                tilt_deg,
                on_stone: 8,
                samples: 8,
                brilliance_pct: 40.0,
                windowing_pct: 25.0,
                extinction_pct: 25.0,
            })
        })
        .collect();
    Design {
        inputs: Inputs {
            id: id.to_owned(),
            source: "made up".to_owned(),
            material: Material {
                name: "Diamond".to_owned(),
                index: None,
                c_axis: [0.0, 1.0, 0.0],
            },
            birefringent: false,
            planes: vec![[0.0, 1.0, 0.0, -1.0]],
        },
        reading: Reading {
            on_stone: 8,
            samples: 8,
            figures,
            zone_shares: [50.0, 50.0, 0.0, 0.0, 0.0],
            cells: made_up_cells(),
            tilt,
        },
    }
}

/// A made-up record of two stones.
fn made_up() -> Golden {
    Golden {
        format: 1,
        model: 2,
        target: "made-up".to_owned(),
        grid: 4,
        designs: vec![made_up_design("a"), made_up_design("b")],
    }
}

/// The record after `change` to its first stone, compared with the unchanged one.
fn after(change: impl FnOnce(&mut Reading)) -> Comparison {
    let mut actual = made_up();
    change(&mut actual.designs[0].reading);
    compare(&made_up(), &actual)
}

/// The failed fields of `found`, as `(stone, field)`.
fn failed(found: &Comparison) -> Vec<(String, String)> {
    found
        .failures()
        .iter()
        .map(|d| (d.design.clone(), d.field.clone()))
        .collect()
}

/// `("a", field)` alone.
fn only_a(field: &str) -> Vec<(String, String)> {
    vec![("a".to_owned(), field.to_owned())]
}

/// Sets the figure `name` of `reading` to `value`.
fn set(reading: &mut Reading, name: &str, value: f32) {
    let figure = reading
        .figures
        .iter_mut()
        .find(|f| f.name == name)
        .expect("a figure of the record");
    figure.value = value;
}

/// A record equals itself, over 2 counts, 34 figures, 5 zones and 48 poses of
/// 5 fields of two stones. Fails when a field is left out of the comparison.
#[test]
fn a_record_passes_against_itself() {
    let found = compare(&made_up(), &made_up());
    assert!(found.passes(), "{:?} {:?}", found.problems, failed(&found));
    assert_eq!(found.deviations.len(), 2 * (2 + 34 + 5 + 48 * 5));
}

/// Every figure passes just inside its bound and fails just beyond it, by its
/// own name: energy 0.05, area two of 8 cells (25 percent), score 0.5, Doubling 0.1. Fails when
/// a figure has another kind's bound or a wrong name in the failure.
#[test]
fn each_figure_fails_just_beyond_its_own_bound() {
    for (name, kind) in FIGURES {
        let (base, inside, beyond) = match kind {
            Kind::Energy => (40.0, 0.049, 0.051),
            Kind::Area => (25.0, 25.0, 25.01),
            Kind::Score => (30.0, 0.5, 0.501),
            Kind::Arcmin => (1.0, 0.099, 0.101),
        };
        for sign in [-1.0_f32, 1.0] {
            let passing = after(|r| set(r, name, sign.mul_add(inside, base)));
            assert!(passing.passes(), "{name}: {:?}", failed(&passing));
            let failing = after(|r| set(r, name, sign.mul_add(beyond, base)));
            assert_eq!(failed(&failing), only_a(name), "{name}");
        }
    }
}

/// Every field of a tilt point passes just inside its bound and fails just
/// beyond it, naming the pose.
#[test]
fn each_tilt_field_fails_just_beyond_its_own_bound() {
    let brilliance = "tilt[0/-60].brilliance_pct";
    assert!(after(|r| r.tilt[0].brilliance_pct = 40.049).passes());
    assert_eq!(
        failed(&after(|r| r.tilt[0].brilliance_pct = 40.051)),
        only_a(brilliance)
    );
    assert!(after(|r| r.tilt[13].windowing_pct = 50.0).passes());
    assert_eq!(
        failed(&after(|r| r.tilt[13].windowing_pct = 50.01)),
        only_a("tilt[45/-45].windowing_pct")
    );
    assert!(after(|r| r.tilt[47].extinction_pct = 0.0).passes());
    assert_eq!(
        failed(&after(|r| r.tilt[47].extinction_pct = 50.01)),
        only_a("tilt[135/60].extinction_pct")
    );
    let cells = after(|r| {
        r.tilt[0].on_stone = 9;
        r.tilt[0].samples = 9;
    });
    assert_eq!(
        failed(&cells),
        vec![
            ("a".to_owned(), "tilt[0/-60].on_stone".to_owned()),
            ("a".to_owned(), "tilt[0/-60].samples".to_owned()),
        ]
    );
}

/// The zone shares of `reading` from its cells, over 8 cells on the stone.
fn shares_over_eight(reading: &mut Reading) {
    for zone in 0..5 {
        let sum: f32 = reading.cells.iter().flatten().map(|c| c[zone]).sum();
        reading.zone_shares[zone] = sum * 12.5;
    }
}

/// The blended zones are compared by the change of the cells' contributions.
/// Two cells moving from red to green pass, three fail, and two moving each way fail although
/// both shares stay. Fails when the shares alone are compared.
#[test]
fn zones_are_compared_cell_by_cell() {
    let red = Some([1.0, 0.0, 0.0, 0.0, 0.0]);
    let green = Some([0.0, 1.0, 0.0, 0.0, 0.0]);
    let moved = |count: usize| {
        after(|r| {
            r.cells[..count].fill(green);
            shares_over_eight(r);
        })
    };
    assert!(moved(2).passes(), "{:?}", failed(&moved(2)));
    assert_eq!(
        failed(&moved(3)),
        vec![
            ("a".to_owned(), "zones.red_pct".to_owned()),
            ("a".to_owned(), "zones.green_pct".to_owned()),
        ]
    );
    let swapped = after(|r| {
        r.cells[..2].fill(green);
        r.cells[4..6].fill(red);
        shares_over_eight(r);
    });
    assert_eq!(swapped.deviations.iter().filter(|d| !d.passes()).count(), 2);
    let zone = swapped.failures()[0];
    assert_eq!((zone.actual, zone.expected), (50.0, 50.0));
    assert!((zone.difference - 50.0).abs() < 1e-9 && (zone.limit - 25.0).abs() < 1e-9);
    // A stored share that its cells do not add up to is no record.
    let found = after(|r| r.zone_shares[0] = 49.0);
    assert_eq!(
        found.problems,
        ["actual a: zones.red_pct: not the sum of its cells"]
    );
}

/// A wrong number of cells fails at `M`, whether the mask agrees with it or
/// not; a moved cell of the same number fails at the mask; an empty mask is no record.
#[test]
fn the_cells_on_the_stone_are_compared_exactly() {
    let grown = after(|r| {
        r.cells[8] = Some([1.0, 0.0, 0.0, 0.0, 0.0]);
        r.on_stone = 9;
        r.samples = 9;
        r.zone_shares = [500.0 / 9.0, 400.0 / 9.0, 0.0, 0.0, 0.0];
    });
    assert_eq!(
        failed(&grown),
        vec![
            ("a".to_owned(), "on_stone".to_owned()),
            ("a".to_owned(), "samples".to_owned()),
        ]
    );
    assert_eq!(grown.problems, ["a: zones.mask: not the recorded mask"]);
    let wrong_count = after(|r| r.on_stone = 9);
    assert!(
        wrong_count
            .problems
            .iter()
            .any(|p| p == "actual a: on_stone: 9 but the mask has 8 cells"),
        "{:?}",
        wrong_count.problems
    );
    let shifted = after(|r| r.cells.swap(0, 8));
    assert_eq!(shifted.problems, ["a: zones.mask: not the recorded mask"]);
    let empty = after(|r| {
        r.cells = vec![None; 16];
        r.on_stone = 0;
        r.samples = 0;
    });
    assert!(!empty.passes());
    assert!(
        empty
            .problems
            .contains(&"actual a: on_stone: empty mask".to_owned()),
        "{:?}",
        empty.problems
    );
}

/// A missing angle, a reversed axis, a value that is not finite, a missing,
/// repeated or unknown figure and a Doubling of zero on a birefringent stone each name their
/// field. Fails when one of them is compared anyway.
#[test]
fn a_broken_reading_names_its_field() {
    let has = |found: &Comparison, problem: &str| {
        assert!(!found.passes(), "{problem}");
        assert!(
            found.problems.iter().any(|p| p == problem),
            "{:?}",
            found.problems
        );
    };
    has(
        &after(|r| {
            r.tilt.remove(5);
        }),
        "actual a: tilt: 47 points, expected 48",
    );
    has(
        &after(|r| r.tilt[..12].reverse()),
        "actual a: tilt[0]: is (0, 60), expected (0, -60)",
    );
    has(
        &after(|r| set(r, "contrast", f32::NAN)),
        "actual a: contrast: not finite",
    );
    has(
        &after(|r| r.cells[0] = Some([f32::NAN; 5])),
        "actual a: cells: a zone share is not finite",
    );
    has(
        &after(|r| r.tilt[3].brilliance_pct = f32::INFINITY),
        "actual a: tilt[3]: not finite",
    );
    has(
        &after(|r| r.figures.retain(|f| f.name != "contrast")),
        "actual a: contrast: missing",
    );
    has(
        &after(|r| {
            let again = r.figures[0].clone();
            r.figures.push(again);
        }),
        "actual a: brilliance_pct: listed twice",
    );
    has(
        &after(|r| r.figures[0].unit = "score".to_owned()),
        "actual a: brilliance_pct: unit \"score\"",
    );
    let mut birefringent = made_up();
    birefringent.designs[0].inputs.birefringent = true;
    set(&mut birefringent.designs[0].reading, "doubling_arcmin", 0.0);
    assert_eq!(
        validate("actual", &birefringent),
        ["actual a: doubling_arcmin: not above zero"]
    );
}

/// A repeated id, a missing stone, other inputs and another model are each
/// named; the six stones are required of the golden.
#[test]
fn stones_are_matched_by_their_ids_and_inputs() {
    let compared = |change: fn(&mut Golden)| {
        let mut actual = made_up();
        change(&mut actual);
        compare(&made_up(), &actual).problems
    };
    assert_eq!(
        compared(|g| g.designs[1].inputs.id = "a".to_owned()),
        ["actual: a: duplicate id"]
    );
    assert_eq!(
        compared(|g| {
            g.designs.pop();
        }),
        ["b: missing from the run"]
    );
    assert_eq!(
        compared(|g| g.designs[0].inputs.planes[0][3] = -1.000_000_1),
        ["a: inputs differ"]
    );
    assert_eq!(
        compared(|g| g.model = 1),
        ["actual: model is 1, expected 2"]
    );
    let missing = require_cases(&made_up());
    assert_eq!(missing.len(), 7, "{missing:?}");
    assert!(missing.contains(&"golden: round_brilliant_zircon: missing".to_owned()));
}

/// The angles of the sweep are both ends and every quarter degree between; a
/// step of zero and a reversed interval give none.
#[test]
fn the_sweep_angles_cover_the_interval() {
    let swept = angles(FROM_DEG, TO_DEG, STEP_DEG);
    assert_eq!(swept.len(), 21);
    assert_eq!(
        (swept[0], swept[1], swept[11], swept[20]),
        (38.0, 38.25, 40.75, 43.0)
    );
    assert_eq!(angles(38.0, 43.0, 0.0), [] as [f32; 0]);
    assert_eq!(angles(43.0, 38.0, 0.25), [] as [f32; 0]);
}

/// Only the pavilion changes with the angle. At 41 degrees the stone is the
/// standard one; at 40 degrees the first main, whose distance is `sin 40 - cos 40 * y0` with the
/// standard's meet height `y0 = (sin 41 - 0.67) / cos 41 = -0.0184720`, has 0.656938, and the
/// culet moves with the point of the mains to 0.849813. Fails when the crown or girdle moves.
#[test]
fn only_the_pavilion_turns_with_the_angle() {
    let standard = StandardGemCuts::standard_round_brilliant();
    for (turned, original) in round_brilliant_with_pavilion(41.0).iter().zip(&standard) {
        for (a, b) in turned.normal.iter().zip(original.normal) {
            assert!((a - b).abs() < 1e-6, "{turned:?} {original:?}");
        }
        assert!(
            (turned.d - original.d).abs() < 1e-6,
            "{turned:?} {original:?}"
        );
    }
    let planes = round_brilliant_with_pavilion(40.0);
    assert_eq!(planes.len(), standard.len());
    assert_eq!(
        planes[..PAVILION_MAINS.start],
        standard[..PAVILION_MAINS.start]
    );
    for main in &planes[PAVILION_MAINS] {
        assert!(
            (main.normal[1] + 40.0_f32.to_radians().cos()).abs() < 1e-6,
            "{main:?}"
        );
        assert!((main.d + 0.656_938).abs() < 1e-5, "{main:?}");
    }
    assert!(
        (planes[CULET].d + 0.849_813).abs() < 1e-5,
        "{:?}",
        planes[CULET]
    );
}

/// The maximum of a made-up curve is its first largest value, ties are all
/// listed, and an empty sweep and a value that is no number are refused.
#[test]
fn the_maximum_lists_its_ties() {
    let found = maximum(&[(1.0, 2.0), (2.0, 5.0), (3.0, 5.0), (4.0, 1.0)]).expect("a curve");
    assert_eq!((found.angle_deg, found.value), (2.0, 5.0));
    assert_eq!(found.tied_deg, [2.0, 3.0]);
    let last = maximum(&[(1.0, 2.0), (2.0, 3.0)]).expect("a curve");
    assert_eq!((last.angle_deg, last.tied_deg), (2.0, vec![2.0]));
    assert!(maximum(&[]).expect_err("empty").contains("empty"));
    assert!(maximum(&[(1.0, f32::NAN), (2.0, 1.0)]).is_err());
}

/// The diagnostic sweep of the pavilion angle of the standard round
/// brilliant in diamond. It prints the curve, its maximum and where that lies against the range
/// of GIA 1998; agreement is information and no bound. Fails for a view without figures.
#[test]
fn pavilion_angle_sweep_diagnostic() {
    let swept = angles(FROM_DEG, TO_DEG, STEP_DEG);
    let curve = sweep(&swept).expect("every angle is measured");
    assert_eq!(curve.len(), swept.len());
    let found = maximum(&curve).expect("a finite curve");
    for (angle, brilliance) in &curve {
        println!("V-P4 pavilion {angle}: table-up Brilliance {brilliance:.4}");
    }
    let (low, high) = REFERENCE_RANGE_DEG;
    println!(
        "V-P4 maximum {:.4} at {} degrees (tied: {:?}); crown 34.5, diamond, standard sky; \
         sweep {FROM_DEG} to {TO_DEG} step {STEP_DEG}; reference range {low} to {high} (GIA \
         1998): {}",
        found.value,
        found.angle_deg,
        found.tied_deg,
        if (low..=high).contains(&found.angle_deg) {
            "inside"
        } else {
            "outside, to be explained"
        }
    );
}
