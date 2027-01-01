//! Only a design without an explicit material needs a usable schedule index.

use super::*;

pub(super) const INVALID_INDICES: [f64; 8] = [
    0.0,
    1.0,
    1.0 + f64::EPSILON,
    -2.0,
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::MAX,
];

pub(super) fn assert_index_problem(error: &MaterialProblem, index: f64) {
    let MaterialProblem::InvalidRefractiveIndex(actual) = error else {
        panic!("unexpected failure: {error}");
    };
    assert_eq!(actual.to_bits(), index.to_bits());
    let expected = if index.is_finite() {
        format!(
            "The refractive index {index} cannot be traced. Enter a finite value that \
             stays above 1 and within range at tracer precision in the Stone tab."
        )
    } else {
        "The refractive index cannot be traced. Enter a finite value that stays above 1 \
         and within range at tracer precision in the Stone tab."
            .to_owned()
    };
    assert_eq!(error.sentence(), expected);
}

#[test]
fn an_invalid_schedule_index_is_refused_only_when_the_design_needs_it() {
    let mut design = fresh_design();
    for index in INVALID_INDICES {
        design.meta.refractive_index = index;
        design.material = MaterialSelection::none();
        let problem = design_stone_material(&design, &[]).expect_err("no usable index to match");
        assert_index_problem(&problem, index);

        design.material = named("Diamond");
        let diamond = design_stone_material(&design, &[]).expect("named material");
        assert_eq!(
            diamond.source(),
            &MaterialSource::Named("Diamond".to_owned())
        );
        assert_eq!(
            diamond.n_d(),
            f64::from(GemMaterial::diamond().dispersion.n_d())
        );

        design.material = MaterialSelection {
            refractive_index_override: Some(1.72),
            ..MaterialSelection::none()
        };
        let typed = design_stone_material(&design, &[]).expect("typed material");
        assert_eq!(typed.source(), &MaterialSource::Typed(1.72));
        assert_eq!(typed.n_d(), 1.72);
    }
}

#[test]
fn a_missing_material_message_never_prints_a_nonfinite_index() {
    for index in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            MaterialProblem::NoMaterial(index).sentence(),
            "Pick a target material in the Stone tab. This design names none and has \
             no usable refractive index."
        );
    }
}
