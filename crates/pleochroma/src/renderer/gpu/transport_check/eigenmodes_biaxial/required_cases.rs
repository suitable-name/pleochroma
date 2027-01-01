//! The tensor cases a biaxial bank must hold, identified by the full principal indices, the
//! gamma axis and the actual alpha axis, and stated here apart from the bank generator.

use glam::Vec3;

use crate::optics::materials::GemMaterial;

/// One row of a bank, as the shader reads it.
#[derive(Clone, Copy)]
pub(super) struct BankRow {
    pub(super) indices: [f32; 3],
    pub(super) gamma_axis: [f32; 3],
    pub(super) a_axis_and_flag: [f32; 4],
    pub(super) wave_normal: [f32; 3],
}

/// Which alpha axis a required case carries.
#[derive(Clone, Copy)]
enum Frame {
    /// The gamma-only completion: the four alpha words are zero.
    Unframed,
    /// The stated alpha axis with the flag set.
    Alpha(Vec3),
    /// Two different alpha axes with the flag set, whichever they are.
    TwoFramed,
}

struct Required {
    label: String,
    indices: [f32; 3],
    gamma: Vec3,
    frame: Frame,
    /// The alpha principal axis, when this list states it: the wave normals that depend on it
    /// must then be among the rows.
    principal_alpha: Option<Vec3>,
}

/// The two synthetic repeated-index tensors with their three frames. The turned axes are those
/// of a right-handed turn by 90 and by 37 degrees about gamma, from the completion's alpha axis
/// (`+Y` for gamma `+X`, `+X` for gamma `+Z`).
fn synthetic_cases() -> Vec<Required> {
    let (cos37, sin37) = (0.798_635_5_f32, 0.601_815_f32);
    let tensors = [
        (
            "cancelled row cross",
            [1.5, 1.6, 1.7],
            Vec3::X,
            [Vec3::Y, Vec3::Z, Vec3::new(0.0, cos37, sin37)],
        ),
        (
            "repeated alpha and beta",
            [1.5, 1.5, 1.7],
            Vec3::Z,
            [Vec3::X, Vec3::Y, Vec3::new(cos37, sin37, 0.0)],
        ),
    ];
    let mut required = Vec::new();
    for (name, indices, gamma, [completion, turn90, turn37]) in tensors {
        let frames = [
            ("unframed", Frame::Unframed, completion),
            ("turned 90", Frame::Alpha(turn90), turn90),
            ("turned 37", Frame::Alpha(turn37), turn37),
        ];
        for (frame_name, frame, alpha) in frames {
            required.push(Required {
                label: format!("{name}, {frame_name}"),
                indices,
                gamma,
                frame,
                principal_alpha: Some(alpha),
            });
        }
    }
    required
}

/// The natural built-ins at the D line and the off-axis synthetic, unframed and framed.
fn other_cases() -> Vec<Required> {
    let mut tensors: Vec<(&str, [f32; 3], Vec3)> = ["Alexandrite", "Topaz", "Tanzanite"]
        .into_iter()
        .map(|name| {
            let indicatrix = GemMaterial::by_name(name)
                .and_then(|material| material.biaxial_indicatrix(589.3))
                .expect("a built-in biaxial material");
            (
                name,
                [indicatrix.n_alpha, indicatrix.n_beta, indicatrix.n_gamma],
                indicatrix.axes.z_axis,
            )
        })
        .collect();
    let off_axis = Vec3::new(0.35, 0.82, -0.45).normalize();
    tensors.push(("off-axis synthetic", [1.60, 1.65, 1.75], off_axis));
    let mut required = Vec::new();
    for (name, indices, gamma) in tensors {
        for (frame_name, frame) in [("unframed", Frame::Unframed), ("framed", Frame::TwoFramed)] {
            required.push(Required {
                label: format!("{name}, {frame_name}"),
                indices,
                gamma,
                frame,
                principal_alpha: None,
            });
        }
    }
    required
}

fn close(a: [f32; 3], b: Vec3) -> bool {
    Vec3::from_array(a).abs_diff_eq(b, 1e-5)
}

/// The wave normals that depend on the principal frame: `alpha - beta` and both optic axes.
fn frame_directions(indices: [f32; 3], gamma: Vec3, alpha: Vec3) -> [Vec3; 3] {
    let beta = gamma.cross(alpha);
    let [a, b, g] = indices.map(|n| f64::from(n).powi(-2));
    let along_alpha = ((a - b) / (a - g)).sqrt();
    let along_gamma = ((b - g) / (a - g)).sqrt();
    let optic_axis = |sign: f64| {
        (alpha.as_dvec3() * (sign * along_alpha) + gamma.as_dvec3() * along_gamma)
            .as_vec3()
            .normalize()
    };
    [
        (alpha - beta).normalize(),
        optic_axis(-1.0),
        optic_axis(1.0),
    ]
}

fn holds(rows: &[BankRow], required: &Required) -> bool {
    let of_tensor: Vec<&BankRow> = rows
        .iter()
        .filter(|row| {
            row.indices.map(f32::to_bits) == required.indices.map(f32::to_bits)
                && close(row.gamma_axis, required.gamma)
        })
        .filter(|row| {
            let [x, y, z, flag] = row.a_axis_and_flag;
            match required.frame {
                Frame::Unframed => row.a_axis_and_flag == [0.0; 4],
                Frame::Alpha(alpha) => flag > 0.5 && close([x, y, z], alpha),
                Frame::TwoFramed => flag > 0.5,
            }
        })
        .collect();
    let Some(first) = of_tensor.first() else {
        return false;
    };
    if matches!(required.frame, Frame::TwoFramed)
        && of_tensor.iter().all(|row| {
            row.a_axis_and_flag.map(f32::to_bits) == first.a_axis_and_flag.map(f32::to_bits)
        })
    {
        return false;
    }
    required.principal_alpha.is_none_or(|alpha| {
        frame_directions(required.indices, required.gamma, alpha)
            .iter()
            .all(|&wanted| of_tensor.iter().any(|row| close(row.wave_normal, wanted)))
    })
}

/// The labels of the required cases `rows` lacks.
pub(super) fn missing_cases(rows: &[BankRow]) -> Vec<String> {
    synthetic_cases()
        .into_iter()
        .chain(other_cases())
        .filter(|required| !holds(rows, required))
        .map(|required| required.label)
        .collect()
}

/// The real bank lacks nothing, and each of three omissions is reported under its own label
/// although another tensor with `n_alpha = 1.5` stays in the bank.
pub(super) fn assert_bank_holds_every_case(rows: &[BankRow]) {
    assert_eq!(missing_cases(rows), [] as [String; 0]);

    let is_tensor = |row: &BankRow, indices: [f32; 3]| {
        row.indices.map(f32::to_bits) == indices.map(f32::to_bits)
    };
    let framed = |row: &BankRow| row.a_axis_and_flag[3] > 0.5;

    let without_framed: Vec<BankRow> = rows
        .iter()
        .copied()
        .filter(|row| !(is_tensor(row, [1.5, 1.5, 1.7]) && framed(row)))
        .collect();
    assert_eq!(
        missing_cases(&without_framed),
        [
            "repeated alpha and beta, turned 90",
            "repeated alpha and beta, turned 37"
        ]
    );

    let without_unframed: Vec<BankRow> = rows
        .iter()
        .copied()
        .filter(|row| !is_tensor(row, [1.5, 1.6, 1.7]) || framed(row))
        .collect();
    assert_eq!(
        missing_cases(&without_unframed),
        ["cancelled row cross, unframed"]
    );

    let identity_marked_rotated: Vec<BankRow> = rows
        .iter()
        .copied()
        .map(|mut row| {
            if is_tensor(&row, [1.5, 1.6, 1.7]) && !framed(&row) {
                row.a_axis_and_flag[3] = 1.0;
            }
            row
        })
        .collect();
    assert_eq!(
        missing_cases(&identity_marked_rotated),
        ["cancelled row cross, unframed"]
    );
}
