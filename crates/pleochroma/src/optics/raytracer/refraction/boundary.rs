//! Solve the lossless anisotropic plane interface by matching tangential E and H.

use glam::{DMat3, DVec2, DVec3, Mat3, Vec3};

use super::{
    boundary_math::{Complex, Field, match_fields},
    boundary_modes::{Mode, incident_eigenfields, iso_pair, outgoing},
    boundary_roots::Dielectric,
    boundary_shares::conserve,
};
use crate::{
    cast::f64_to_f32,
    optics::{birefringence::BiaxialIndicatrix, polarization::StokesVector},
};

#[derive(Clone, Copy, Debug)]
pub struct BoundaryCrystal {
    pub(crate) indices: Vec3,
    pub(crate) axes: Mat3,
    /// True for a labelled ordinary/extraordinary material. A biaxial degeneracy keeps
    /// the fast/slow labels even when its numerical indices meet the uniaxial limit.
    pub(crate) ordinary_extraordinary: bool,
}

impl BoundaryCrystal {
    pub(crate) fn uniaxial(n_o: f32, n_e: f32, axis: Vec3) -> Self {
        let ind = BiaxialIndicatrix::uniaxial(n_o, n_e, axis);
        Self {
            indices: Vec3::new(n_o, n_o, n_e),
            axes: ind.axes,
            ordinary_extraordinary: true,
        }
    }

    pub(crate) const fn biaxial(ind: BiaxialIndicatrix) -> Self {
        Self {
            indices: Vec3::new(ind.n_alpha, ind.n_beta, ind.n_gamma),
            axes: ind.axes,
            ordinary_extraordinary: false,
        }
    }

    fn local(self, frame: DMat3) -> Dielectric {
        let indices = self.indices.as_dvec3();
        let z = self.axes.z_axis.as_dvec3().normalize();
        let y = z.cross(self.axes.x_axis.as_dvec3()).normalize();
        let x = y.cross(z);
        let axes = frame.transpose() * DMat3::from_cols(x, y, z);
        let optic_axis = if indices.x == indices.y {
            Some(axes.z_axis)
        } else if indices.y == indices.z {
            Some(axes.x_axis)
        } else {
            None
        };
        Dielectric {
            indices,
            axes,
            isotropic: indices.x == indices.y && indices.y == indices.z,
            optic_axis,
        }
    }
}

#[derive(Clone, Copy)]
pub struct BoundaryIncident {
    pub(crate) direction: Vec3,
    pub(crate) normal: Vec3,
    /// Incident positive-Q axis from the existing incidence-frame rotation.
    pub(crate) s_axis: Vec3,
    pub(crate) inside: bool,
    pub(crate) second_mode: bool,
    /// The actual field at an incoming exact biaxial degeneracy, carried with the path.
    pub(crate) carried_e: Option<Vec3>,
}

#[derive(Clone, Copy, Debug)]
pub struct BoundaryChannel {
    pub(crate) k: Vec3,
    pub(crate) s: Vec3,
    /// Eigenfield and label of a single-mode crystal ray. Coherent channels carry Stokes.
    pub(crate) field: Option<(Vec3, bool, f32)>,
    jones: [[Complex; 2]; 2],
    single_incident: bool,
    /// Electric-field azimuth in the outgoing Stokes frame for a single crystal mode.
    azimuth: DVec2,
}

impl BoundaryChannel {
    pub(crate) fn stokes(self, incident: StokesVector) -> StokesVector {
        let [a, b] = self.jones;
        let ss = coherence(a, a, incident, self.single_incident).0.x;
        if self.field.is_some() {
            let DVec2 { x, y } = self.azimuth;
            let (cos, sin) = (x.mul_add(x, -y * y), 2.0 * x * y);
            return StokesVector::new(
                f64_to_f32(ss),
                f64_to_f32(ss * cos),
                f64_to_f32(ss * sin),
                0.0,
            );
        }
        let pp = coherence(b, b, incident, self.single_incident).0.x;
        let sp = coherence(a, b, incident, self.single_incident).0;
        StokesVector::new(
            f64_to_f32(ss + pp),
            f64_to_f32(ss - pp),
            f64_to_f32(2.0 * sp.x),
            f64_to_f32(-2.0 * sp.y),
        )
    }

    pub(crate) fn unpolarized_power(self) -> f32 {
        self.stokes(StokesVector::unpolarized(1.0)).intensity()
    }
}

fn coherence(a: [Complex; 2], b: [Complex; 2], input: StokesVector, single: bool) -> Complex {
    if single {
        return a[0] * b[0].conj() * f64::from(input.i);
    }
    let ss = f64::midpoint(f64::from(input.i), f64::from(input.q));
    let pp = 0.5 * (f64::from(input.i) - f64::from(input.q));
    let sp = Complex(DVec2::new(
        0.5 * f64::from(input.u),
        -0.5 * f64::from(input.v),
    ));
    a[0] * b[0].conj() * ss
        + a[1] * b[1].conj() * pp
        + a[0] * b[1].conj() * sp
        + a[1] * b[0].conj() * sp.conj()
}

#[derive(Clone, Copy)]
pub struct BoundaryChannels {
    /// Index 0 is the air channel; 1 and 2 are crystal channels in mode order.
    /// The air channel is reflected at entry and transmitted at exit.
    pub(crate) channels: [Option<BoundaryChannel>; 3],
}

fn interface_frame(incident: BoundaryIncident) -> DMat3 {
    let z = -incident.normal.as_dvec3().normalize();
    let mut x = incident.s_axis.as_dvec3().cross(z).normalize_or_zero();
    if x == DVec3::ZERO {
        let seed = if z.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
        x = z.cross(seed).normalize();
    }
    DMat3::from_cols(x, z.cross(x), z)
}

fn incident_pair(
    incident: BoundaryIncident,
    crystal: Dielectric,
    frame: DMat3,
    ordinary_extraordinary: bool,
) -> ([Mode; 2], bool) {
    let direction = frame.transpose() * incident.direction.as_dvec3().normalize();
    if !incident.inside {
        return (iso_pair(Field::real(direction), 1.0), false);
    }
    let (eigen, repeated) = incident_eigenfields(crystal, direction, ordinary_extraordinary);
    let (index, mut e) = eigen[usize::from(incident.second_mode)];
    let q = Field::real(index * direction);
    if crystal.isotropic || (repeated && crystal.optic_axis.is_some()) {
        return (iso_pair(q, index), false);
    }
    if repeated && let Some(carried) = incident.carried_e {
        e = frame.transpose() * carried.as_dvec3().normalize();
    }
    let mode = Mode::new(q, Field::real(e));
    ([mode, mode], true)
}

#[derive(Clone, Copy)]
pub(super) struct NormalizedMode {
    pub(super) mode: Mode,
    pub(super) amplitudes: [Complex; 2],
    /// The mode is an outgoing channel. A tangent wave has no flux and is open only when the
    /// energy balance gives it a share.
    pub(super) open: bool,
}

impl NormalizedMode {
    fn new(mode: Mode, amplitudes: [Complex; 2], input: &[Mode; 2], single: bool) -> Self {
        let gain = |i: usize| (mode.power.abs() / input[i].power).sqrt();
        let open = mode.propagates && mode.power != 0.0;
        let amplitudes = if open {
            [
                amplitudes[0] * gain(0),
                if single {
                    Complex::ZERO
                } else {
                    amplitudes[1] * gain(1)
                },
            ]
        } else {
            [Complex::ZERO; 2]
        };
        Self {
            mode,
            amplitudes,
            open,
        }
    }

    fn direction(self) -> DVec3 {
        self.mode.wave.normalize()
    }
}

fn coherent(modes: &[NormalizedMode; 2], frame: DMat3, single: bool) -> Option<BoundaryChannel> {
    let first = modes[0];
    if !first.open {
        return None;
    }
    let k = first.direction();
    let s = (DVec3::Y - k.y * k).normalize();
    let p = k.cross(s).normalize();
    let row = |axis: DVec3| {
        std::array::from_fn(|i| {
            modes[0].amplitudes[i] * modes[0].mode.e.re.dot(axis)
                + modes[1].amplitudes[i] * modes[1].mode.e.re.dot(axis)
        })
    };
    Some(BoundaryChannel {
        k: (frame * k).as_vec3(),
        s: (frame * first.mode.energy_direction()).as_vec3(),
        field: None,
        jones: [row(s), row(p)],
        single_incident: single,
        azimuth: DVec2::ZERO,
    })
}

fn crystal_channel(
    out: NormalizedMode,
    frame: DMat3,
    second: bool,
    single: bool,
) -> Option<BoundaryChannel> {
    if !out.open {
        return None;
    }
    let k = out.direction();
    let e = out.mode.e.re.normalize();
    let s_axis = (DVec3::Y - k.y * k).normalize();
    Some(BoundaryChannel {
        k: (frame * k).as_vec3(),
        s: (frame * out.mode.energy_direction()).as_vec3(),
        field: Some((
            (frame * e).as_vec3(),
            second,
            f64_to_f32(out.mode.wave.length()),
        )),
        jones: [out.amplitudes, [Complex::ZERO; 2]],
        single_incident: single,
        azimuth: DVec2::new(e.dot(s_axis), e.dot(k.cross(s_axis))).normalize(),
    })
}

/// Two crystal modes with one wave normal and one energy direction are one coherent wave.
pub(super) fn one_wave(a: Mode, b: Mode) -> bool {
    (a.wave - b.wave).length() < 64.0 * f64::EPSILON
        && (a.energy_direction() - b.energy_direction()).length() < 256.0 * f64::EPSILON
}

fn crystal_channels(
    mut modes: [NormalizedMode; 2],
    dielectric: Dielectric,
    frame: DMat3,
    single: bool,
    ordinary_extraordinary: bool,
) -> [Option<BoundaryChannel>; 2] {
    if modes.iter().all(|mode| mode.open) && one_wave(modes[0].mode, modes[1].mode) {
        return [coherent(&modes, frame, single), None];
    }
    let affinity = |m: NormalizedMode| {
        let (eigen, _) = incident_eigenfields(dielectric, m.direction(), ordinary_extraordinary);
        let n = m.mode.wave.length();
        (n - eigen[0].0).abs() - (n - eigen[1].0).abs()
    };
    if !modes[0].open || !modes[1].open {
        let mut single_open = [None; 2];
        if let Some(mode) = modes.into_iter().find(|mode| mode.open) {
            let second = affinity(mode) > 0.0;
            single_open[usize::from(second)] = crystal_channel(mode, frame, second, single);
        }
        return single_open;
    }
    if affinity(modes[0]) > affinity(modes[1]) {
        modes.swap(0, 1);
    }
    [
        crystal_channel(modes[0], frame, false, single),
        crystal_channel(modes[1], frame, true, single),
    ]
}

const fn air() -> Dielectric {
    Dielectric {
        indices: DVec3::ONE,
        axes: DMat3::IDENTITY,
        isotropic: true,
        optic_axis: None,
    }
}

/// Fields at a polished crystal/air boundary. Evanescent fields remain in the linear
/// system and have no output channel. None denotes a degenerate crossing or failed
/// numerical solve, so callers can distinguish it from total internal reflection. Test builds
/// only: production callers take [`solve_crystal_boundary_checked`] and report the failure.
#[cfg(test)]
pub fn solve_crystal_boundary(
    incident: BoundaryIncident,
    crystal: BoundaryCrystal,
) -> Option<BoundaryChannels> {
    solve_crystal_boundary_checked(incident, crystal).ok()
}

#[derive(Clone, Copy, Debug)]
pub enum BoundaryFailure {
    /// The incident wave is not finite. A finite wave without incident flux is no failure: it is
    /// reflected into itself.
    NonFiniteIncident,
    FieldSolve,
}

pub fn solve_crystal_boundary_checked(
    incident: BoundaryIncident,
    crystal: BoundaryCrystal,
) -> Result<BoundaryChannels, BoundaryFailure> {
    let frame = interface_frame(incident);
    let dielectric = crystal.local(frame);
    let (input, single) =
        incident_pair(incident, dielectric, frame, crystal.ordinary_extraordinary);
    if !input
        .iter()
        .all(|m| m.power.is_finite() && m.wave.is_finite())
    {
        return Err(BoundaryFailure::NonFiniteIncident);
    }
    if !input.iter().all(|m| m.power > 0.0) {
        return Ok(reflected_into_itself(incident, &input, single, frame));
    }
    let (mut modes, amplitudes) =
        match_boundary(incident.inside, dielectric, &input, single, outgoing)?;
    conserve(&mut modes, &amplitudes, single);
    Ok(boundary_channels(
        modes,
        dielectric,
        frame,
        single,
        crystal.ordinary_extraordinary,
    ))
}

/// No incident flux is the flat limit of the boundary: the reflectance is one, into the wave
/// itself, which keeps its wave normal, energy direction, field and all of its light.
fn reflected_into_itself(
    incident: BoundaryIncident,
    input: &[Mode; 2],
    single: bool,
    frame: DMat3,
) -> BoundaryChannels {
    let whole = |mode, amplitudes| NormalizedMode {
        mode,
        amplitudes,
        open: true,
    };
    let one = Complex::real(1.0);
    let second = if single { Complex::ZERO } else { one };
    let pair = [
        whole(input[0], [one, Complex::ZERO]),
        whole(input[1], [Complex::ZERO, second]),
    ];
    let channels = if !incident.inside {
        [coherent(&pair, frame, single), None, None]
    } else if !single {
        [None, coherent(&pair, frame, single), None]
    } else {
        let channel = crystal_channel(pair[0], frame, incident.second_mode, single);
        if incident.second_mode {
            [None, None, channel]
        } else {
            [None, channel, None]
        }
    };
    BoundaryChannels { channels }
}

/// One side's outgoing pair: [`outgoing`], or its first pass alone in the tests.
type Outgoing = fn(Dielectric, DVec2, f64) -> Option<[Mode; 2]>;

/// The four outgoing modes (air, air, crystal, crystal) scaled to unit incident flux, and the
/// solved field amplitudes they come from.
fn match_boundary(
    inside: bool,
    dielectric: Dielectric,
    input: &[Mode; 2],
    single: bool,
    crystal_pair: Outgoing,
) -> Result<([NormalizedMode; 4], [[Complex; 2]; 4]), BoundaryFailure> {
    let tangent = input[0].wave.truncate();
    let into_crystal = if inside { -1.0 } else { 1.0 };
    let air_modes = outgoing(air(), tangent, -into_crystal).ok_or(BoundaryFailure::FieldSolve)?;
    let crystal_modes =
        crystal_pair(dielectric, tangent, into_crystal).ok_or(BoundaryFailure::FieldSolve)?;
    let modes = [
        air_modes[0],
        air_modes[1],
        crystal_modes[0],
        crystal_modes[1],
    ];
    let columns = std::array::from_fn(|i| {
        let sign = if i < 2 { -into_crystal } else { into_crystal };
        modes[i].components().map(|x| x * -sign)
    });
    let mut inc = input.map(Mode::components);
    if single {
        inc[1] = [Complex::ZERO; 4];
    }
    let amplitudes = match_fields(columns, inc).ok_or(BoundaryFailure::FieldSolve)?;
    let normalized =
        std::array::from_fn(|i| NormalizedMode::new(modes[i], amplitudes[i], input, single));
    Ok((normalized, amplitudes))
}

fn boundary_channels(
    [a0, a1, c0, c1]: [NormalizedMode; 4],
    dielectric: Dielectric,
    frame: DMat3,
    single: bool,
    ordinary_extraordinary: bool,
) -> BoundaryChannels {
    let [first, second] =
        crystal_channels([c0, c1], dielectric, frame, single, ordinary_extraordinary);
    BoundaryChannels {
        channels: [coherent(&[a0, a1], frame, single), first, second],
    }
}

/// The first pass alone (neither the second selection pass nor the energy correction), so a
/// test can compare the production result with it bit for bit. `None` where the first pass
/// gives no result.
#[cfg(test)]
pub fn first_pass_channels(
    incident: BoundaryIncident,
    crystal: BoundaryCrystal,
) -> Option<BoundaryChannels> {
    let frame = interface_frame(incident);
    let dielectric = crystal.local(frame);
    let oe = crystal.ordinary_extraordinary;
    let (input, single) = incident_pair(incident, dielectric, frame, oe);
    if !input.iter().all(|m| m.power > 0.0 && m.power.is_finite()) {
        return None;
    }
    let first = super::boundary_modes::outgoing_first_pass;
    let (modes, _) = match_boundary(incident.inside, dielectric, &input, single, first).ok()?;
    Some(boundary_channels(modes, dielectric, frame, single, oe))
}
