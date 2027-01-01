//! Source-index and partial-shift refusals at the census measurement boundary.

use super::{
    super::load::{SourceRef, open_subject},
    Context, Output, Subject, process,
};
use crate::{
    args::{CensusArgs, Command, parse},
    materials::Catalogue,
};

fn partial_shift_args() -> CensusArgs {
    let words = "census --templates --targets 1.8 --crown fixed --shift-part 0.5 --out-dir stones"
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let Command::Census(args) = parse(&words).expect("valid census arguments") else {
        panic!("expected census arguments");
    };
    args
}

fn measure(subject: &Subject, args: &CensusArgs) -> Output {
    process(
        subject,
        &Context {
            args,
            catalogue: &Catalogue::default(),
        },
    )
}

fn assert_unchecked(output: &Output, reason: &str) {
    let [row] = output.rows.as_slice() else {
        panic!("expected one unchecked row");
    };
    assert_eq!(row.text("status"), "unchecked");
    assert_eq!(row.text("capture"), reason);
    assert_eq!(row.text("mode"), "");
    assert_eq!(row.num("ri_from"), None);
    assert_eq!(output.files, [] as [(String, String); 0]);
}

#[test]
fn census_refuses_a_nonfinite_source_index_before_measuring() {
    let args = partial_shift_args();
    let mut subject = open_subject(&SourceRef::Template(2), None);
    for index in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let design = subject.design.as_mut().expect("the template opens");
        design.material.refractive_index_override = Some(index);
        assert_unchecked(
            &measure(&subject, &args),
            "The refractive index cannot be traced. Enter a finite value that stays above 1 and \
             within range at tracer precision in the Stone tab.",
        );
    }
}

#[test]
fn census_refuses_a_nonfinite_shift_part_before_measuring() {
    let mut args = partial_shift_args();
    let subject = open_subject(&SourceRef::Template(2), None);
    for part in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        args.shift_part = Some(part);
        assert_unchecked(
            &measure(&subject, &args),
            "Enter a finite fraction of the critical-angle change.",
        );
    }
}

#[test]
fn census_measures_a_valid_partial_shift() {
    let args = partial_shift_args();
    let subject = open_subject(&SourceRef::Template(2), None);
    let output = measure(&subject, &args);
    let [row] = output.rows.as_slice() else {
        panic!("expected one shift row");
    };
    assert_eq!(row.text("capture"), "ok");
    assert_eq!(row.text("mode"), "shift");
    assert_eq!(row.text("status"), "valid", "{}", row.text("reasons"));
    assert_eq!(row.num("shift_part"), Some(0.5));
    assert_eq!(output.files.len(), 1);
}
