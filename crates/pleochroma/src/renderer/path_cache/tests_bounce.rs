//! Tests of the bounce expansion: `expand_reporting` against `expand`, `expand`'s optics-table
//! Fresnel and independent normal-incidence and critical-angle crystal cases.

use glam::Vec3;

use super::{
    bounce::{BounceInput, Child, EventKind, PathState, expand, expand_reporting, prepare_bounce},
    build::HeroContext,
    record::{COMB_LEN, COMB_NM, REFERENCE_SLOT},
    tests_support::{Rig, glass, uniaxial_glass},
};
use crate::optics::{
    materials::GemMaterial,
    polarization::{MuellerMatrix, StokesVector},
    raytracer::{
        Ray, camera::HitRecord, intersect_stone::intersect_stone_soa_side,
        refraction::InjectedFieldSolveFailure, transport::PreparedMaterial,
    },
    tables::{FRESNEL_REL_TOLERANCE, OpticsTables, fresnel_amplitudes, reflection_amplitudes},
};

/// The hero context of the reference comb slot.
fn hero_of<'a>(prepared: &PreparedMaterial<'a>) -> HeroContext<'a> {
    let (ctx, cache) = prepared.ray_context(COMB_NM, REFERENCE_SLOT);
    HeroContext { ctx, cache }
}

/// A camera ray from above that enters the unit cube through its top face.
fn outside_ray() -> Ray {
    Ray {
        origin: Vec3::new(0.2, 3.0, 0.1),
        dir: Vec3::new(-0.05, -1.0, 0.02).normalize(),
    }
}

/// A ray inside the unit cube that leaves through its +X face.
fn inside_ray() -> Ray {
    Ray {
        origin: Vec3::new(-0.5, 0.1, 0.1),
        dir: Vec3::new(1.0, 0.1, 0.05).normalize(),
    }
}

/// An unpolarized unit-intensity state travelling along `ray`.
fn state_of(ray: Ray, inside: bool) -> PathState {
    PathState {
        k: ray.dir,
        inside,
        is_ext: false,
        stokes: [StokesVector::unpolarized(1.0); COMB_LEN],
        hero_mode: None,
    }
}

/// The intersector's hit of `ray` and its verdict on entering or leaving.
fn hit_for(rig: &Rig, ray: Ray) -> (HitRecord, Option<bool>) {
    intersect_stone_soa_side(
        ray,
        &rig.soa,
        rig.planes.len(),
        crate::geometry::tool::PreparedTools::none(),
    )
    .expect("the ray meets the cube")
}

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

fn stokes_close(a: &StokesVector, b: &StokesVector, tolerance: f32) -> bool {
    close(a.i, b.i, tolerance)
        && close(a.q, b.q, tolerance)
        && close(a.u, b.u, tolerance)
        && close(a.v, b.v, tolerance)
}

fn assert_children_close(a: &[Child], b: &[Child], label: &str) {
    assert_eq!(a.len(), b.len(), "{label}: child count");
    for (x, y) in a.iter().zip(b) {
        assert_eq!(x.kind, y.kind, "{label}");
        assert_eq!(x.state.inside, y.state.inside, "{label}");
        assert_eq!(x.state.is_ext, y.state.is_ext, "{label}");
        assert_eq!(x.diverged, y.diverged, "{label}");
        assert!((x.state.k - y.state.k).length() < 1.0e-5, "{label}: k");
        assert!((x.s - y.s).length() < 1.0e-5, "{label}: s");
        for (p, q) in x.state.stokes.iter().zip(&y.state.stokes) {
            assert!(stokes_close(p, q, 1.0e-5), "{label}: {p:?} vs {q:?}");
        }
    }
}

/// The reporting variant expands the same children as `expand`.
#[test]
fn expand_reporting_returns_the_children_of_expand() {
    let rig = Rig::cube_from_above(uniaxial_glass());
    let prepared = PreparedMaterial::new(&rig.material);
    let hero = hero_of(&prepared);
    let ray = inside_ray();
    let (hit, side) = hit_for(&rig, ray);
    let input = prepare_bounce(
        &hero,
        &rig.planes,
        state_of(ray, true),
        ray,
        &hit,
        side,
        None,
    );
    let (children, dropped) = expand_reporting(&input);
    assert_children_close(&children, &expand(&input), "reporting");
    assert_eq!(dropped, 0.0);
}

/// The channel-`k` reflection the tracer's table-aware helper gives for the bounce in `input`.
fn tracer_reflection(
    hero: &HeroContext<'_>,
    input: &BounceInput<'_, '_>,
    k: usize,
) -> StokesVector {
    let geo = input.geo.as_ref().expect("isotropic Fresnel geometry");
    let cos_t = (1.0 - geo.sin2_t_ch[k]).max(0.0).sqrt();
    let (r_s, r_p) = reflection_amplitudes(
        hero.cache.tables.as_deref(),
        geo.n1_ch[k],
        geo.n2_ch[k],
        geo.cos_i,
        cos_t,
    );
    input.state.stokes[k].apply_matrix(&MuellerMatrix::fresnel_reflection(r_s, r_p))
}

/// The channel-`k` transmission the tracer's table-aware helper gives for the bounce in `input`.
fn tracer_transmission(
    hero: &HeroContext<'_>,
    input: &BounceInput<'_, '_>,
    k: usize,
) -> StokesVector {
    let geo = input.geo.as_ref().expect("isotropic Fresnel geometry");
    let (n1, n2) = (geo.n1_ch[k], geo.n2_ch[k]);
    let sin2_t = (n1 / n2).powi(2) * geo.cos_i.mul_add(-geo.cos_i, 1.0);
    let cos_t = (1.0 - sin2_t).max(0.0).sqrt();
    let amplitudes = fresnel_amplitudes(hero.cache.tables.as_deref(), n1, n2, geo.cos_i, cos_t);
    let matrix = MuellerMatrix::fresnel_transmission(
        n1,
        n2,
        geo.cos_i,
        cos_t,
        amplitudes.t_s,
        amplitudes.t_p,
    );
    input.state.stokes[k].apply_matrix(&matrix).scale(1.0)
}

/// With tables on `expand`'s per-channel Fresnel is the tracer's helper's, within the table
/// tolerance of the closed form; with tables off it is the closed form, bit for bit.
#[test]
fn expand_follows_the_optics_tables_like_the_tracer() {
    let rig = Rig::cube_from_above(glass());
    let ray = outside_ray();
    let (hit, side) = hit_for(&rig, ray);
    let state = state_of(ray, false);
    let off = PreparedMaterial::new(&rig.material).with_optics_tables(OpticsTables::Off);
    let on = PreparedMaterial::new(&rig.material).with_optics_tables(OpticsTables::On);
    let (hero_off, hero_on) = (hero_of(&off), hero_of(&on));
    assert!(hero_off.cache.tables.is_none());
    assert!(hero_on.cache.tables.is_some());

    let input_off = prepare_bounce(&hero_off, &rig.planes, state, ray, &hit, side, None);
    let input_on = prepare_bounce(&hero_on, &rig.planes, state, ray, &hit, side, None);
    let (children_off, children_on) = (expand(&input_off), expand(&input_on));
    assert_eq!(children_off.len(), 2);
    assert_eq!(children_on.len(), 2);
    assert_eq!(children_on[0].kind, EventKind::Reflect);
    assert_eq!(children_on[1].kind, EventKind::Transmit);

    let tolerance = 8.0 * FRESNEL_REL_TOLERANCE;
    for k in 0..COMB_LEN {
        // Tables on: exactly the tracer's helper.
        assert_eq!(
            children_on[0].state.stokes[k],
            tracer_reflection(&hero_on, &input_on, k),
            "reflection, channel {k}"
        );
        assert_eq!(
            children_on[1].state.stokes[k],
            tracer_transmission(&hero_on, &input_on, k),
            "transmission, channel {k}"
        );
        // Tables off: the closed form `expand` computes inline.
        let geo = input_off.geo.as_ref().expect("isotropic Fresnel geometry");
        let (n1, n2) = (geo.n1_ch[k], geo.n2_ch[k]);
        let cos_t = (1.0 - geo.sin2_t_ch[k]).max(0.0).sqrt();
        let r_s =
            f32::mul_add(n2, -cos_t, n1 * geo.cos_i) / f32::mul_add(n2, cos_t, n1 * geo.cos_i);
        let r_p =
            f32::mul_add(n1, -cos_t, n2 * geo.cos_i) / f32::mul_add(n1, cos_t, n2 * geo.cos_i);
        let inline =
            input_off.state.stokes[k].apply_matrix(&MuellerMatrix::fresnel_reflection(r_s, r_p));
        assert_eq!(
            children_off[0].state.stokes[k], inline,
            "closed form, channel {k}"
        );
        assert_eq!(
            children_off[1].state.stokes[k],
            tracer_transmission(&hero_off, &input_off, k),
            "closed-form transmission, channel {k}"
        );
        // And the two agree to the table tolerance.
        for child in 0..2 {
            let (a, b) = (
                &children_on[child].state.stokes[k],
                &children_off[child].state.stokes[k],
            );
            assert!(
                stokes_close(a, b, tolerance),
                "child {child}, channel {k}: {a:?} vs {b:?}"
            );
        }
    }
}

fn boundary_at<'x, 'a>(
    hero: &'x HeroContext<'a>,
    k: Vec3,
    normal: Vec3,
    inside: bool,
) -> BounceInput<'x, 'a> {
    BounceInput {
        hero,
        state: state_of(
            Ray {
                origin: Vec3::ZERO,
                dir: k,
            },
            inside,
        ),
        normal,
        plane_normal: if normal == Vec3::Z {
            Vec3::NEG_Y
        } else {
            Vec3::Y
        },
        geo: None,
    }
}

/// At a principal-axis plane the two tangential E/H pairs decouple. Their transmitted
/// normal flux is independently 4n/(1+n)^2 times the incoming flux of that polarization.
#[test]
fn normal_biaxial_entry_uses_each_polarizations_admittance() {
    let mut material = GemMaterial::new_custom("biaxial flux probe", 1.65, 0.0, 0.5, [0.0; 3]);
    material.biaxial_delta_beta_alpha = Some(0.25);
    material.c_axis = Vec3::Z;
    material.alpha_axis = Some(Vec3::X);
    let prepared = PreparedMaterial::new(&material);
    let hero = hero_of(&prepared);
    let mut input = boundary_at(&hero, Vec3::NEG_Z, Vec3::Z, false);
    input.state.stokes = [StokesVector::new(1.0, 0.5, 0.0, 0.0); COMB_LEN];
    let (children, dropped) = expand_reporting(&input);
    let ind = material
        .biaxial_indicatrix(COMB_NM[REFERENCE_SLOT])
        .expect("test biaxial indices");
    let flux = |n: f32, power: f32| 4.0 * n * power / (1.0 + n).powi(2);
    let (alpha, beta) = (flux(ind.n_alpha, 0.25), flux(ind.n_beta, 0.75));
    assert_eq!(children.len(), 3);
    assert_eq!(dropped, 0.0);
    for channel in 0..COMB_LEN {
        let reflected = children[0].state.stokes[channel];
        let first = children[1].state.stokes[channel];
        let second = children[2].state.stokes[channel];
        assert!((first.i - alpha).abs() < 2.0e-6);
        assert!((second.i - beta).abs() < 2.0e-6);
        assert!((first.q + alpha).abs() < 2.0e-6);
        assert!((second.q - beta).abs() < 2.0e-6);
        assert!((reflected.i + alpha + beta - 1.0).abs() < 2.0e-6);
        assert!(first.u.abs() < 2.0e-6 && second.u.abs() < 2.0e-6);
    }
    assert!(
        children[1..]
            .iter()
            .all(|child| child.s.distance(Vec3::NEG_Z) < 2.0e-6)
    );

    // The alpha polarization has a positive physical flux below a proposal floor.
    let q = 0.999_999_2;
    input.state.stokes = [StokesVector::new(1.0, q, 0.0, 0.0); COMB_LEN];
    let (children, dropped) = expand_reporting(&input);
    let tiny = flux(ind.n_alpha, 0.5 * (1.0 - q));
    assert!(tiny > 0.0 && tiny < 1.0e-6);
    assert_eq!(children.len(), 3);
    assert_eq!(dropped, 0.0);
    assert!((children[1].state.stokes[REFERENCE_SLOT].i - tiny).abs() < 1.0e-11);
}

#[test]
fn axial_uniaxial_entry_retains_coherent_polarization() {
    let mut material = uniaxial_glass();
    material.c_axis = Vec3::Z;
    let prepared = PreparedMaterial::new(&material);
    let hero = hero_of(&prepared);
    let mut input = boundary_at(&hero, Vec3::NEG_Z, Vec3::Z, false);
    let incoming = StokesVector::new(1.0, 0.25, 0.35, -0.5);
    input.state.stokes = [incoming; COMB_LEN];
    let children = expand(&input);
    assert_eq!(children.len(), 2, "one coherent transmitted direction");
    let n = hero.cache.n_o_ch[REFERENCE_SLOT];
    let t = 4.0 * n / (1.0 + n).powi(2);
    assert!(stokes_close(
        &children[1].state.stokes[REFERENCE_SLOT],
        &incoming.scale(t),
        2.0e-6
    ));
    assert!(!children[1].state.is_ext);
    assert!(children[1].state.hero_mode.is_none());
}

/// The children of `kind`, which must exist and carry energy.
fn required(children: &[Child], kind: EventKind) -> Result<Vec<&Child>, String> {
    let found: Vec<&Child> = children.iter().filter(|child| child.kind == kind).collect();
    let energy: f32 = found
        .iter()
        .flat_map(|child| &child.state.stokes)
        .map(|stokes| stokes.i)
        .sum();
    if found.is_empty() || energy.is_nan() || energy <= 0.0 {
        return Err(format!("no {kind:?} child with energy in {children:?}"));
    }
    Ok(found)
}

/// Asserts that the children are exactly those of `kinds`, each kind present with energy, and
/// that each child says `diverged`.
fn assert_events(children: &[Child], kinds: &[EventKind], diverged: bool) {
    let mut expected = 0;
    for &kind in kinds {
        let found = required(children, kind).unwrap_or_else(|error| panic!("{error}"));
        expected += found.len();
    }
    assert_eq!(expected, children.len(), "no other event: {children:?}");
    assert!(
        children.iter().all(|child| child.diverged == diverged),
        "{children:?}"
    );
}

/// Ordinary incidence gives a closed-form critical test, even when reflection mixes modes.
///
/// Each case requires its reflected and transmitted children before their
/// flags are read, so losing the reflected child fails here.
#[test]
fn uniaxial_internal_reflection_reports_divergence_like_the_transmitted_child() {
    let material =
        GemMaterial::new_custom("cache test dispersive uniaxial", 1.8, 0.12, 0.008, [0.0; 3]);
    let prepared = PreparedMaterial::new(&material);
    let (_, cache) = prepared.ray_context(COMB_NM, 0);
    let a = cache.n_o_ch[0];
    let b = cache.n_o_ch[COMB_LEN - 1];
    let sin = 2.0 / (a + b);
    let k = Vec3::new((-sin).mul_add(sin, 1.0).sqrt(), 0.0, sin).normalize();
    let mut closed_hero_checked = false;
    let mut open_hero_checked = false;
    for hero_index in [0, COMB_LEN - 1] {
        let (ctx, cache) = prepared.ray_context(COMB_NM, hero_index);
        let hero = HeroContext { ctx, cache };
        let input = boundary_at(&hero, k, Vec3::NEG_X, true);
        let (children, dropped) = expand_reporting(&input);
        let expected_closed = hero.cache.n_o_ch[hero_index] * k.z > 1.0;
        if expected_closed {
            assert_events(&children, &[EventKind::TotalReflect], true);
            assert!(dropped > 0.0, "other wavelengths still transmit");
            closed_hero_checked = true;
        } else {
            assert_events(&children, &[EventKind::Reflect, EventKind::Transmit], true);
            let exit = required(&children, EventKind::Transmit).expect("hero air exit")[0];
            for (i, s) in exit.state.stokes.iter().enumerate() {
                assert_eq!(s.i > 0.0, hero.cache.n_o_ch[i] * k.z < 1.0);
            }
            open_hero_checked = true;
        }
    }
    assert!(closed_hero_checked && open_hero_checked);

    let hero = hero_of(&prepared);
    let children = expand(&boundary_at(&hero, Vec3::X, Vec3::NEG_X, true));
    assert_events(&children, &[EventKind::Reflect, EventKind::Transmit], false);

    // Negative control: an empty set, and one without the required event, are not accepted.
    assert!(required(&[], EventKind::Reflect).is_err());
    let transmitted: Vec<Child> = children
        .into_iter()
        .filter(|child| child.kind == EventKind::Transmit)
        .collect();
    assert!(required(&transmitted, EventKind::Reflect).is_err());
}

/// After an internal reflection in a uniaxial crystal each reflected child travels along the
/// Poynting direction of its own mode: the ordinary one along its wave normal `k`, the
/// extraordinary one along the normal of its dispersion surface,
/// `n_e^2 (k . c) c + n_o^2 (k - (k . c) c)` for the optic axis `c`.
#[test]
fn internal_reflection_children_follow_their_own_mode() {
    let rig = Rig::cube_from_above(uniaxial_glass());
    let prepared = PreparedMaterial::new(&rig.material);
    let hero = hero_of(&prepared);
    let ray = inside_ray();
    let (hit, side) = hit_for(&rig, ray);
    let input = prepare_bounce(
        &hero,
        &rig.planes,
        state_of(ray, true),
        ray,
        &hit,
        side,
        None,
    );
    let n_o = hero.cache.n_o_ch[REFERENCE_SLOT];
    let n_e = hero.cache.n_e_ch[REFERENCE_SLOT];
    let axis = hero.ctx.c_axis.normalize();

    let (mut ordinary, mut extraordinary) = (0, 0);
    for child in expand(&input)
        .iter()
        .filter(|child| child.state.inside && child.kind == EventKind::Reflect)
    {
        let k = child.state.k;
        let along = axis * k.dot(axis);
        let expected = if child.state.is_ext {
            extraordinary += 1;
            let s = (along * n_e.powi(2) + (k - along) * n_o.powi(2)).normalize();
            assert!(s.distance(k) > 1.0e-4, "the case has no walk-off: {s:?}");
            s
        } else {
            ordinary += 1;
            k
        };
        assert!(
            child.s.distance(expected) < 1.0e-5,
            "extraordinary = {}: {:?} vs {expected:?}",
            child.state.is_ext,
            child.s
        );
    }
    assert_eq!((ordinary, extraordinary), (1, 1), "one child of each mode");
}

/// Fails when a failed field solve of the hero is not reported as dropped power, or when a wave
/// without incident flux (it leaves the facet's side) is dropped instead of reflected into
/// itself with all of its light.
#[test]
fn a_failed_incident_crossing_is_reported_as_unresolved_power() {
    let material = uniaxial_glass();
    let prepared = PreparedMaterial::new(&material);
    let hero = hero_of(&prepared);
    let input = boundary_at(&hero, Vec3::X, Vec3::X, true);

    let (children, dropped) = expand_reporting(&input);
    assert_events(&children, &[EventKind::TotalReflect], false);
    assert!(
        (children[0].state.k - Vec3::X).length() <= 1e-6,
        "{children:?}"
    );
    for s in &children[0].state.stokes {
        assert!((s.i - 1.0).abs() <= 1e-6, "{s:?}");
    }
    assert_eq!(dropped, 0.0);

    let _injected = InjectedFieldSolveFailure::channel(hero.ctx.hero_idx);
    let (children, dropped) = expand_reporting(&input);
    assert!(children.is_empty());
    assert_eq!(dropped, 1.0);
}
