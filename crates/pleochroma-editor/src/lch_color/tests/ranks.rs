//! Typed rows following the number of directions of a stone.

use super::*;

#[test]
fn typed_rows_follow_the_rank() {
    use TensorRank::{Biaxial, Isotropic, Uniaxial};
    let blue = [50.0, 40.0, 265.0];
    let green = [60.0, 40.0, 140.0];
    let red = [45.0, 50.0, 30.0];
    let mean_of = |rows: &[[f64; 3]]| {
        let mut sum = [0.0; 3];
        for row in rows {
            let lab = lch_to_lab(*row);
            sum = [sum[0] + lab[0], sum[1] + lab[1], sum[2] + lab[2]];
        }
        let count = f64::from(u32::try_from(rows.len()).expect("a few rows"));
        lab_to_lch(sum.map(|total| total / count))
    };

    assert_eq!(lch_for_rank(&[blue], Isotropic), [blue]);
    assert_eq!(lch_for_rank(&[blue], Uniaxial), [blue, blue]);
    assert_eq!(lch_for_rank(&[blue], Biaxial), [blue; 3]);

    let two = [blue, green];
    let mean = lch_for_rank(&two, Isotropic);
    assert_eq!(mean, [mean_of(&two)]);
    assert!((mean[0][0] - 55.0).abs() < 1e-9, "{mean:?}");
    assert_eq!(lch_for_rank(&two, Uniaxial), two);
    assert_eq!(lch_for_rank(&two, Biaxial), [blue, blue, green]);

    let three = [blue, red, green];
    assert_eq!(lch_for_rank(&three, Isotropic), [mean_of(&three)]);
    assert_eq!(lch_for_rank(&three, Uniaxial), [blue, green]);
    assert_eq!(lch_for_rank(&three, Biaxial), three);

    let spread = lch_for_rank(&[blue], Biaxial);
    let back = lch_for_rank(&spread, Isotropic)[0];
    assert!(
        back.iter().zip(blue).all(|(a, b)| (a - b).abs() < 1e-9),
        "{back:?}"
    );
    for rank in [Isotropic, Uniaxial, Biaxial] {
        assert_eq!(lch_for_rank(&[], rank), [] as [[f64; 3]; 0]);
    }
}
