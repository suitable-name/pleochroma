//! The face-up tone of the center, mid and rim regions at table-up (detector S12).
//!
//! The rays are the table-up cells of a pattern grid: the same stone points, the same ray origins
//! and the same regions as [`super::pattern`] gives for the request of [`REGION_LIGHTNESS_GRID`]
//! cells without a rock. Each returned ray is offered to the tone accumulator of its region with the
//! weight and the path the face-up figure uses, so a region's lightness is the lightness the
//! face-up tone would give for the rays of that region alone.

use glam::Vec3;

use super::{
    camera::camera_view_basis,
    classify::{ApertureSampleContext, RayClassification, classify_ray},
    finished::FinishedStone,
    pattern::{
        PatternRequest, REGION_CENTER, REGION_MID, REGION_OFF_STONE, REGION_RIM,
        evaluate_pattern_stack_finished, pattern_cell_point, pattern_grid_half_extent,
    },
    pose_batch::resolve_threads,
    prepared::PreparedEval,
    tone::{ToneAccumulator, ToneIlluminant},
};
use crate::optics::{
    materials::GemMaterial,
    raytracer::{EnvironmentSource, Ray},
};

/// Cells across the face of the grid the region lightness is traced on.
pub const REGION_LIGHTNESS_GRID: u16 = 40;

/// Grid half extent, in girdle half-widths, when the design does not measure (as `pattern`).
const FALLBACK_EXTENT_FACTOR: f32 = 1.05;
/// The ray origins stand this many times as far back as the fan's (as `pattern`).
const STANDOFF_FACTOR: f32 = 2.0;
/// A worker asks the cancel hook before every this many cells.
const CANCEL_STRIDE: usize = 64;

/// What one traced cell gives the tone.
#[derive(Debug, Clone, Copy)]
enum Outcome {
    /// The ray missed the stone: not counted.
    Miss,
    /// The ray hit the stone and was not visibly returned.
    Counted,
    /// The ray was visibly returned: Fresnel weight, internal path, path per principal axis.
    Returned(f32, f32, [f32; 3]),
}

/// The camera of the table-up pose and the offset of the ray origins from their stone points.
#[derive(Clone, Copy)]
struct Frame {
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    behind: Vec3,
}

/// What the workers share.
struct Tracer<'a, 'p> {
    prepared: &'a PreparedEval<'p>,
    points: &'a [(f32, f32)],
    frame: Frame,
    threads: usize,
    cancelled: &'a (dyn Fn() -> bool + Sync),
}

impl Tracer<'_, '_> {
    /// The outcomes of the cells in `indices`, in that order; `None` when cancelled.
    ///
    /// Worker `t` takes the cells `t`, `t + threads`, ... and every outcome lands in the slot it
    /// owns, so the result does not depend on the thread count.
    fn trace(&self, indices: &[usize]) -> Option<Vec<Outcome>> {
        let threads = self.threads.clamp(1, indices.len().max(1));
        if threads == 1 {
            return self.worker(indices, 0, 1);
        }
        let per_thread: Vec<Option<Vec<Outcome>>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|first| scope.spawn(move || self.worker(indices, first, threads)))
                .collect();
            let mut joined = Vec::with_capacity(threads);
            for handle in handles {
                joined.push(
                    handle
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                );
            }
            joined
        });
        let mut out = vec![Outcome::Miss; indices.len()];
        for (first, values) in per_thread.into_iter().enumerate() {
            for (k, value) in values?.into_iter().enumerate() {
                out[first + k * threads] = value;
            }
        }
        Some(out)
    }

    /// The cells `first`, `first + step`, ... of `indices`; `None` on cancel.
    fn worker(&self, indices: &[usize], first: usize, step: usize) -> Option<Vec<Outcome>> {
        let prepared = self.prepared;
        let frame = self.frame;
        let ctx = ApertureSampleContext {
            // The tone of a pleochroic stone needs each ray's path per principal axis.
            stone: prepared.stone_with_principal(),
            nd: prepared.nd,
            n_f: prepared.n_f,
            n_c: prepared.n_c,
            cam_forward: frame.forward,
            cam_right: frame.right,
            cam_up: frame.up,
            fan: prepared.fan,
            lighting: &prepared.lighting,
            want_fire: false,
        };
        let mut out = Vec::with_capacity(indices.len() / step + 1);
        for (done, &index) in indices.iter().skip(first).step_by(step).enumerate() {
            if done.is_multiple_of(CANCEL_STRIDE) && (self.cancelled)() {
                return None;
            }
            out.push(trace_cell(&ctx, frame.behind, self.points[index]));
        }
        Some(out)
    }
}

/// The outcome of the ray through the stone point `(x, z)` along the view direction.
fn trace_cell(ctx: &ApertureSampleContext<'_>, behind: Vec3, (x, z): (f32, f32)) -> Outcome {
    let ray = Ray {
        origin: Vec3::new(x, 0.0, z) + behind,
        dir: ctx.cam_forward,
    };
    match classify_ray(ctx, ray, -ctx.cam_forward, None) {
        None => Outcome::Miss,
        Some(RayClassification::Returned(returned)) => Outcome::Returned(
            returned.transmittance,
            returned.path_len,
            returned.principal_path,
        ),
        Some(_) => Outcome::Counted,
    }
}

/// The index of a region code in the result: center 0, mid 1, rim 2.
const fn slot_of(region: u8) -> Option<usize> {
    match region {
        REGION_CENTER => Some(0),
        REGION_MID => Some(1),
        REGION_RIM => Some(2),
        _ => None,
    }
}

/// CIELAB lightness (0 to 100) of the light the center, mid and rim regions return table-up.
///
/// The regions are those of the pattern grid ([`REGION_LIGHTNESS_GRID`] cells across), and the
/// lightness is the face-up tone's `l_star` of the rays of one region alone, under `environment`;
/// a pleochroic material keeps the per-ray axis paths as the face-up tone does. `None` when
/// `cancelled` answered `true` or when the stone has no planes; a region that returns no light
/// reads 0. The cells are split over at most `max_threads` workers (`None` = the machine's
/// parallelism) that each write the slots they own, and the accumulators are fed in cell order, so
/// the result is bit-identical for any thread count.
#[must_use]
pub fn evaluate_region_lightness_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<[f32; 3]> {
    let prepared = PreparedEval::new_finished(stone.geom, stone.finishes, material, environment)?;
    if cancelled() {
        return None;
    }
    let request = PatternRequest {
        grid: REGION_LIGHTNESS_GRID,
        rock_deg: [0.0; 3],
        rock_axes_deg: [0.0, 90.0],
        half_cell_shift: false,
    };
    let regions = evaluate_pattern_stack_finished(
        stone,
        material,
        environment,
        &request,
        max_threads,
        cancelled,
    )?
    .region;
    let half_extent = pattern_grid_half_extent(stone.geom.planes)
        .unwrap_or_else(|| prepared.fan.half_width() * FALLBACK_EXTENT_FACTOR);
    let side = usize::from(REGION_LIGHTNESS_GRID);
    let points: Vec<(f32, f32)> = (0..side * side)
        .map(|cell| {
            pattern_cell_point(
                half_extent,
                REGION_LIGHTNESS_GRID,
                false,
                cell / side,
                cell % side,
            )
        })
        .collect();
    let (forward, right, up) = camera_view_basis(0.0, 90.0_f32.to_radians());
    let tracer = Tracer {
        prepared: &prepared,
        points: &points,
        frame: Frame {
            forward,
            right,
            up,
            behind: prepared.fan.origin(forward, right, up, 0.0, 0.0) * STANDOFF_FACTOR,
        },
        threads: resolve_threads(max_threads),
        cancelled,
    };
    let on_stone: Vec<usize> = regions
        .iter()
        .enumerate()
        .filter(|&(_, &region)| region != REGION_OFF_STONE)
        .map(|(index, _)| index)
        .collect();
    let outcomes = tracer.trace(&on_stone)?;
    let half_width = prepared.fan.half_width();
    let mut accumulators: [ToneAccumulator; 3] = std::array::from_fn(|_| {
        if prepared.is_pleochroic() {
            ToneAccumulator::with_principal_paths(half_width)
        } else {
            ToneAccumulator::new(half_width)
        }
    });
    for (&index, outcome) in on_stone.iter().zip(&outcomes) {
        let Some(slot) = slot_of(regions[index]) else {
            continue;
        };
        let accumulator = &mut accumulators[slot];
        match *outcome {
            Outcome::Miss => {}
            Outcome::Counted => accumulator.count_total(),
            Outcome::Returned(weight, path_len, principal_path) => {
                accumulator.count_total();
                accumulator.offer_principal(weight, path_len, principal_path);
            }
        }
    }
    let illuminant = ToneIlluminant::for_environment(environment);
    Some(accumulators.map(|accumulator| accumulator.finish(material, illuminant).l_star))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
        optics::{
            absorption::{AbsorptionBand, AbsorptionTensor},
            materials::body_color::BODY_COLOR_PRESETS,
            raytracer::LightingPreset,
        },
    };

    fn environment() -> EnvironmentSource<'static> {
        LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95)
    }

    fn lightness(material: &GemMaterial, threads: Option<usize>) -> Option<[f32; 3]> {
        let planes = StandardGemCuts::standard_round_brilliant();
        evaluate_region_lightness_finished(
            FinishedStone::polished(StoneGeometry::planes_only(&planes)),
            material,
            environment(),
            threads,
            &|| false,
        )
    }

    fn absorbing() -> GemMaterial {
        GemMaterial::diamond().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb)
    }

    #[test]
    fn a_colorless_stone_reads_about_one_hundred_in_every_region() {
        let regions = lightness(&GemMaterial::diamond(), None).expect("not cancelled");
        for value in regions {
            assert!((95.0..=100.5).contains(&value), "regions {regions:?}");
        }
    }

    #[test]
    fn an_absorbing_stone_is_no_lighter_in_the_center_than_at_the_rim() {
        let [center, mid, rim] = lightness(&absorbing(), None).expect("not cancelled");
        assert!((0.0..=100.5).contains(&center) && (0.0..=100.5).contains(&mid));
        assert!(center <= rim + 1.0, "center {center}, rim {rim}");
        assert!(rim < 99.0, "an absorbing stone is not colorless: rim {rim}");
    }

    #[test]
    fn the_result_is_the_same_twice_and_for_any_thread_count() {
        let material = absorbing();
        let first = lightness(&material, Some(1)).expect("not cancelled");
        assert_eq!(lightness(&material, Some(1)), Some(first));
        assert_eq!(lightness(&material, Some(8)), Some(first));
    }

    /// A tourmaline-like uniaxial stone (the ordinary ray absorbs orange, the extraordinary one
    /// blue; no birefringence, so only the absorption depends on the axis): the principal paths
    /// of the pattern's rays reach the tone, so the region lightness is finite and follows the
    /// optic axis.
    #[test]
    fn a_pleochroic_stones_region_lightness_follows_the_optic_axis() {
        let tourmaline = |c_axis: Vec3| {
            let mut material = GemMaterial::sapphire();
            material.birefringence_delta = 0.0;
            material.absorption = AbsorptionTensor::uniaxial(
                vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
                vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
            );
            material.c_axis = c_axis;
            material
        };
        let along = lightness(&tourmaline(Vec3::Y), None).expect("not cancelled");
        let across = lightness(&tourmaline(Vec3::X), None).expect("not cancelled");
        for value in along.iter().chain(&across) {
            assert!(
                value.is_finite() && (0.0..=100.5).contains(value),
                "{along:?} {across:?}"
            );
        }
        assert_ne!(along.map(f32::to_bits), across.map(f32::to_bits));
    }

    #[test]
    fn a_cancelled_trace_gives_nothing() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let result = evaluate_region_lightness_finished(
            FinishedStone::polished(StoneGeometry::planes_only(&planes)),
            &absorbing(),
            environment(),
            None,
            &|| true,
        );
        assert!(result.is_none());
    }

    #[test]
    fn a_stone_without_planes_gives_nothing() {
        let result = evaluate_region_lightness_finished(
            FinishedStone::polished(StoneGeometry::planes_only(&[])),
            &absorbing(),
            environment(),
            None,
            &|| false,
        );
        assert!(result.is_none());
    }
}
