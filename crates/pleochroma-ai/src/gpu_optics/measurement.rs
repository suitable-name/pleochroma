//! Required pose coverage and the ordered Full average.
use super::{OpticalMeasurement, ScoredOptics};
use pleochroma::color::metrics::FaceUpTone;
use pleochroma_cut_core::{ObjectiveComponents, optimize::ObjectiveFidelity};

pub(super) fn assemble(
    rows: &[Option<[f32; 3]>],
    tone: FaceUpTone,
    fidelity: ObjectiveFidelity,
) -> ScoredOptics {
    let measured = rows.iter().flatten().count();
    // Fast needs its face-up ray fan. Full needs face-up for tone and all tilt-sweep
    // poses for its components. The face-up tone pose is excluded from that average.
    let values = match (fidelity, rows) {
        (ObjectiveFidelity::Fast, [Some(row)]) => Some(*row),
        (ObjectiveFidelity::Full, [Some(_), sweep @ ..])
            if measured == rows.len() && !sweep.is_empty() =>
        {
            let mut sum = [0.0_f64; 3];
            for row in sweep.iter().flatten() {
                for (sum, &value) in sum.iter_mut().zip(row) {
                    *sum += f64::from(value);
                }
            }
            Some(sum.map(|value| (value / sweep.len() as f64) as f32))
        }
        _ => None,
    };
    let [brilliance, extinction, windowing] = values.unwrap_or([f32::NAN; 3]);
    ScoredOptics {
        components: ObjectiveComponents {
            tilt_brilliance_pct: brilliance,
            extinction_pct: extinction,
            windowing_pct: windowing,
        },
        tone,
        poses: measured,
        measurement: if values.is_some() {
            OpticalMeasurement::Complete
        } else {
            OpticalMeasurement::MissingRequiredPoses
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_all_misses_are_unusable_and_blocked_hits_are_measured_zero() {
        let missing = assemble(&[None], FaceUpTone::NONE, ObjectiveFidelity::Fast);
        assert_eq!(
            missing.measurement,
            OpticalMeasurement::MissingRequiredPoses
        );
        assert_eq!(missing.poses, 0);
        assert!(missing.components.tilt_brilliance_pct.is_nan());
        let blocked = assemble(&[Some([0.0; 3])], FaceUpTone::NONE, ObjectiveFidelity::Fast);
        assert_eq!(blocked.measurement, OpticalMeasurement::Complete);
        assert_eq!(blocked.poses, 1);
        assert_eq!(
            blocked.components.tilt_brilliance_pct.to_bits(),
            0.0_f32.to_bits()
        );
    }

    #[test]
    fn full_requires_face_up_and_every_sweep_pose() {
        let measured = Some([10.0, 20.0, 30.0]);
        for rows in [[None, measured, measured], [measured, None, measured]] {
            let partial = assemble(&rows, FaceUpTone::NONE, ObjectiveFidelity::Full);
            assert_eq!(
                partial.measurement,
                OpticalMeasurement::MissingRequiredPoses
            );
            assert_eq!(partial.poses, 2);
            assert!(partial.components.windowing_pct.is_nan());
        }
        let rows = [Some([100.0; 3]), Some([30.0, 0.0, 50.0]), measured];
        let full = assemble(&rows, FaceUpTone::NONE, ObjectiveFidelity::Full);
        assert_eq!(full.measurement, OpticalMeasurement::Complete);
        assert_eq!(full.poses, 3);
        assert_eq!(
            full.components.tilt_brilliance_pct.to_bits(),
            20.0_f32.to_bits()
        );
        assert_eq!(full.components.extinction_pct.to_bits(), 10.0_f32.to_bits());
        assert_eq!(full.components.windowing_pct.to_bits(), 40.0_f32.to_bits());
    }
}
