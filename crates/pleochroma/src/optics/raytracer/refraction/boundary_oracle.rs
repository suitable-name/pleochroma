//! Independent real-root Maxwell oracle for a tilted noncoplanar air/crystal entry.
//! This case has four real crystal roots, including two outgoing modes. The oracle brackets
//! zeros of the full 3×3 determinant and matches fields by 4×4 determinants.

use glam::{DMat3, DMat4, DVec3, DVec4};

use super::boundary::{BoundaryCrystal, BoundaryIncident};
use crate::optics::polarization::StokesVector;

struct Field {
    e: DVec3,
    h: DVec3,
}

impl Field {
    fn new(q: DVec3, e: DVec3) -> Self {
        Self { e, h: q.cross(e) }
    }

    fn tangential(&self) -> DVec4 {
        DVec4::new(self.e.x, self.e.y, self.h.x, self.h.y)
    }

    fn flux(&self) -> f64 {
        self.e.cross(self.h).z.abs()
    }
}

fn maxwell(eps: DMat3, q: DVec3) -> DMat3 {
    let identity = DMat3::IDENTITY * q.length_squared();
    let outer = DMat3::from_cols(q.x * q, q.y * q, q.z * q);
    eps + outer - identity
}

fn outgoing_roots(eps: DMat3, transverse: DVec3, bound: f64) -> [DVec3; 2] {
    let q = |z| transverse + z * DVec3::Z;
    let delta = |z| maxwell(eps, q(z)).determinant();
    let mut lo = 0.0;
    let mut f_lo = delta(lo);
    let mut found = Vec::new();
    for i in 1..=4096 {
        let hi = bound * f64::from(i) / 4096.0;
        let f_hi = delta(hi);
        if f_lo.is_sign_negative() != f_hi.is_sign_negative() {
            let (mut a, mut b) = (lo, hi);
            for _ in 0..55 {
                let m = f64::midpoint(a, b);
                if delta(m).is_sign_negative() == f_lo.is_sign_negative() {
                    a = m;
                } else {
                    b = m;
                }
            }
            found.push(q(f64::midpoint(a, b)));
        }
        lo = hi;
        f_lo = f_hi;
    }
    found
        .try_into()
        .expect("two distinct forward roots in the reference bank")
}

fn electric(eps: DMat3, wave: DVec3) -> DVec3 {
    // Set one component to unity and solve the other two equations. Pick the largest
    // principal minor so the reference system is well conditioned.
    let maxw = maxwell(eps, wave);
    let minor = |first: usize, second: usize| {
        maxw.col(first)[first].mul_add(
            maxw.col(second)[second],
            -(maxw.col(first)[second] * maxw.col(second)[first]),
        )
    };
    let (lead, next) = [(0, 1), (0, 2), (1, 2)]
        .into_iter()
        .max_by(|&(lead0, next0), &(lead1, next1)| {
            minor(lead0, next0)
                .abs()
                .total_cmp(&minor(lead1, next1).abs())
        })
        .expect("principal minors");
    let rest = 3 - lead - next;
    let det = minor(lead, next);
    assert!(
        det.abs() > 0.015,
        "oracle minor must be well-conditioned, det={det}"
    );
    let mut field = DVec3::ONE;
    field[lead] = (-maxw.col(rest)[lead]).mul_add(
        maxw.col(next)[next],
        maxw.col(next)[lead] * maxw.col(rest)[next],
    ) / det;
    field[next] = (-maxw.col(lead)[lead]).mul_add(
        maxw.col(rest)[next],
        maxw.col(lead)[next] * maxw.col(rest)[lead],
    ) / det;
    let field = field.normalize();
    assert!((maxw * field).length() < 5e-12);
    field
}

fn amplitudes(columns: [DVec4; 4], field: &Field) -> [f64; 4] {
    let det = DMat4::from_cols_array_2d(&columns.map(|v| v.to_array())).determinant();
    assert!(det.abs() > 0.1);
    std::array::from_fn(|i| {
        let mut cols = columns;
        cols[i] = -field.tangential();
        DMat4::from_cols_array_2d(&cols.map(|v| v.to_array())).determinant() / det
    })
}

pub(super) fn oblique_flux(
    crystal: BoundaryCrystal,
    incident: BoundaryIncident,
    eps: DMat3,
    stokes: StokesVector,
) -> [f64; 4] {
    let dir = incident.direction.as_dvec3().normalize();
    let s_pol = DVec3::Z.cross(dir).normalize();
    let refl = DVec3::new(dir.x, dir.y, -dir.z);
    let outgoing = outgoing_roots(
        eps,
        DVec3::new(dir.x, dir.y, 0.0),
        f64::from(crystal.indices.z) + 1.0,
    );
    let fields = [
        Field::new(refl, s_pol),
        Field::new(refl, refl.cross(s_pol)),
        Field::new(outgoing[0], electric(eps, outgoing[0])),
        Field::new(outgoing[1], electric(eps, outgoing[1])),
    ];
    let columns = std::array::from_fn(|idx| {
        if idx < 2 {
            fields[idx].tangential()
        } else {
            -fields[idx].tangential()
        }
    });
    let inc_s = Field::new(dir, s_pol);
    let inc_p = Field::new(dir, dir.cross(s_pol));
    let amp_s = amplitudes(columns, &inc_s);
    let amp_p = amplitudes(columns, &inc_p);
    assert!(
        amp_s[1].abs() > 0.003 && amp_p[0].abs() > 0.003,
        "off-diagonal Jones terms {amp_s:?} {amp_p:?}"
    );
    let [st_i, st_q, st_u, _] = stokes.to_vec4().to_array().map(f64::from);
    let element = |row: usize, col: usize| {
        let scale = (fields[row].flux() * fields[col].flux()).sqrt() / inc_s.flux();
        let ss = amp_s[row] * amp_s[col];
        let pp = amp_p[row] * amp_p[col];
        let sp = amp_s[row].mul_add(amp_p[col], amp_p[row] * amp_s[col]);
        scale
            * (0.5 * st_u).mul_add(
                sp,
                st_i.midpoint(st_q).mul_add(ss, st_i.midpoint(-st_q) * pp),
            )
    };
    [
        element(0, 0) + element(1, 1),
        element(2, 2),
        element(3, 3),
        2.0 * element(0, 1),
    ]
}
