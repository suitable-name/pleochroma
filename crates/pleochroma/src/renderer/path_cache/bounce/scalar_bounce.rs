//! The isotropic Fresnel bounce of the branch tree.

use super::{
    BounceInput, Child, EventKind, PathState, ctx_tables, reflect, reflection_stokes, refracted,
};
use crate::optics::{
    polarization::MuellerMatrix, raytracer::refraction::BounceRefractionGeometry,
    tables::fresnel_amplitudes,
};

pub(super) fn scalar(b: &BounceInput<'_, '_>, geo: &BounceRefractionGeometry) -> Vec<Child> {
    let st = b.state;
    let (stokes, diverged) = reflection_stokes(geo, &st.stokes, ctx_tables(b));
    let k = reflect(st.k, b.normal);
    let total = geo.sin2_t > 1.0;
    let reflected = Child {
        state: PathState { k, stokes, ..st },
        s: k,
        kind: if total {
            EventKind::TotalReflect
        } else {
            EventKind::Reflect
        },
        diverged,
    };
    if total {
        vec![reflected]
    } else {
        vec![reflected, transmit(b, geo, diverged)]
    }
}

fn transmit(b: &BounceInput<'_, '_>, geo: &BounceRefractionGeometry, diverged: bool) -> Child {
    let st = b.state;
    let k = refracted(st.k, b.normal, geo.n1 / geo.n2, geo.cos_i);
    let mut stokes = st.stokes;
    for (i, slot) in stokes.iter_mut().enumerate() {
        let (n1, n2) = (geo.n1_ch[i], geo.n2_ch[i]);
        let sin2_t = geo.sin2_t_ch[i];
        if sin2_t > 1.0 {
            *slot = slot.scale(0.0);
            continue;
        }
        let cos_t = (1.0 - sin2_t).max(0.0).sqrt();
        let amplitudes = fresnel_amplitudes(ctx_tables(b), n1, n2, geo.cos_i, cos_t);
        let matrix = MuellerMatrix::fresnel_transmission(
            n1,
            n2,
            geo.cos_i,
            cos_t,
            amplitudes.t_s,
            amplitudes.t_p,
        );
        *slot = slot.apply_matrix(&matrix);
    }
    Child {
        state: PathState {
            k,
            inside: !st.inside,
            stokes,
            hero_mode: None,
            ..st
        },
        s: k,
        kind: EventKind::Transmit,
        diverged,
    }
}
