//! Tests of the pieces of the solver: derivatives, linear algebra, quantiles and settings.

use super::*;

// ---------------------------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------------------------

#[test]
fn the_basis_derivative_matches_a_central_difference() {
    let model = SmoothBasisModel::new(2);
    let mut params = log_linear(0.05, 0.1);
    params.extend(log_linear(0.2, -0.1));
    let mut out = vec![0.0; 2 * BANDS];
    for zone in 0..2 {
        for lambda in [430.0, 520.0, 610.0] {
            model.dalpha(zone, lambda, &params, &mut out);
            for p in 0..2 * BANDS {
                let h = 1e-6;
                let mut up = params.clone();
                up[p] += h;
                let mut down = params.clone();
                down[p] -= h;
                let numeric =
                    (model.alpha(zone, lambda, &up) - model.alpha(zone, lambda, &down)) / (2.0 * h);
                assert!(
                    (out[p] - numeric).abs() <= 1e-6f64.mul_add(numeric.abs(), 1e-7),
                    "zone {zone} param {p}"
                );
            }
        }
    }
}

#[test]
fn the_chromophore_derivative_of_a_linear_element_is_the_absorption_itself() {
    let model = ChromophoreModel::new("tourmaline", &[], 1).expect("tourmaline");
    let ids = model.elements().to_vec();
    let mn = ids
        .iter()
        .position(|e| e == "Mn")
        .expect("Mn is selectable");
    let mut params: Vec<f64> = (0..ids.len()).map(|i| model.log_amount(i, 0.0)).collect();
    params[mn] = model.log_amount(mn, 0.05);
    let mut out = vec![0.0; ids.len()];
    model.dalpha(0, 520.0, &params, &mut out);
    let alpha = model.alpha(0, 520.0, &params);
    assert!(alpha > 1e-3, "the Mn band must absorb at 520 nm: {alpha}");
    // The Mn band is linear in the amount, so d alpha / d ln(amount) = alpha minus what the
    // other (floor) elements contribute. With the GaussianEnergy basis, the tails of other
    // chromophores (like Fe IVCT) are wider and contribute more at 520 nm (~2.6%).
    assert!(
        (out[mn] / alpha - 1.0).abs() < 0.03,
        "{} against {alpha}",
        out[mn]
    );
}

#[test]
fn the_chromophore_model_resolves_the_same_tensor_as_the_recipe() {
    let model = ChromophoreModel::new("tourmaline", &[], 2).expect("tourmaline");
    let n = model.elements().len();
    assert_eq!(model.n_params(), 2 * n);
    let params: Vec<f64> = (0..2 * n).map(|p| model.log_amount(p % n, 0.02)).collect();
    let tensors = super::super::models::FitModel::tensors(&model, &params);
    assert_eq!(tensors.len(), 2);
    assert_eq!(tensors[0], tensors[1], "equal parameters give equal zones");
}

#[test]
fn linear_algebra_helpers_solve_and_invert() {
    let a = [4.0, 1.0, 0.0, 1.0, 3.0, 1.0, 0.0, 1.0, 2.0];
    let x = solve_spd(&a, 3, &[1.0, 2.0, 3.0]).expect("positive definite");
    for row in 0..3 {
        let sum: f64 = (0..3).map(|c| a[row * 3 + c] * x[c]).sum();
        assert!((sum - [1.0, 2.0, 3.0][row]).abs() < 1e-12);
    }
    let inverse = inverse_spd(&a, 3).expect("positive definite");
    for i in 0..3 {
        for j in 0..3 {
            let sum: f64 = (0..3).map(|k| a[i * 3 + k] * inverse[k * 3 + j]).sum();
            assert!((sum - f64::from(u8::from(i == j))).abs() < 1e-12);
        }
    }
    assert!(
        solve_spd(&[1.0, 2.0, 2.0, 1.0], 2, &[1.0, 1.0]).is_none(),
        "indefinite"
    );
}

#[test]
fn the_chi_square_quantile_matches_the_tables() {
    let z99 = 2.326_347_874;
    for (df, table) in [(1.0, 6.635), (2.0, 9.210), (5.0, 15.086), (10.0, 23.209)] {
        let q = chi_square_quantile(z99, df);
        assert!(
            (q / table - 1.0).abs() < 0.03,
            "df {df}: {q} against {table}"
        );
    }
}

#[test]
fn morans_i_separates_blocks_from_a_checkerboard_and_noise() {
    let (w, h) = (8, 8);
    let valid = vec![true; w * h];
    let blocks: Vec<f64> = (0..w * h)
        .map(|i| if i % w < w / 2 { 1.0 } else { -1.0 })
        .collect();
    let checker: Vec<f64> = (0..w * h)
        .map(|i| {
            if (i % w + i / w).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            }
        })
        .collect();
    assert!(moran_i(&blocks, &valid, w, h) > 0.7);
    assert!(moran_i(&checker, &valid, w, h) < -0.9);
    let mut noise = Noise(3);
    let random: Vec<f64> = (0..400).map(|_| noise.gauss()).collect();
    assert!(moran_i(&random, &vec![true; 400], 20, 20).abs() < 0.2);
    assert_eq!(moran_i(&blocks, &vec![false; w * h], w, h), 0.0);
}

#[test]
fn bad_settings_are_rejected() {
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    for config in [
        FitConfig {
            seeds: 0,
            ..quick_config()
        },
        FitConfig {
            gain_sigma: 0.0,
            ..quick_config()
        },
        FitConfig {
            gain_mean_sigma: 0.0,
            ..quick_config()
        },
        FitConfig {
            roughness: Some(super::super::RoughnessSearch {
                min: 0.5,
                max: 0.1,
                evaluations: 5,
            }),
            ..quick_config()
        },
    ] {
        let result = fit_records(
            &records,
            &photos,
            &config,
            &AtomicBool::new(false),
            &mut |_| {},
        );
        assert!(matches!(result.err(), Some(FitError::BadConfig(_))));
    }
}
