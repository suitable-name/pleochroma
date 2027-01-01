//! The face-up tone of the center, mid and rim regions at table-up (detector S12).
//!
//! The rating's own pose is traced once into a ledger of [`REGION_LIGHTNESS_GRID`] cells a side.
//! The view square of that pose is the pattern square, so cell `(i, j)` of the ledger is point
//! `(i, j)` of the grid [`super::pattern`] lays out, and has its region. Every leaf that left
//! through the stone is offered to the tone accumulator of its cell's region with the light the
//! eye gets from it, as the face-up tone is read ([`super::tone::sink::ToneSink`]), so a
//! region's lightness is the lightness the face-up tone would give for the cells of that region
//! alone.

use super::{
    finished::FinishedStone,
    ledger::{
        Head, Leaf, LeafPaths, Ledger, LedgerSink, Sky, metric_sky, trace_pose_ledger_cancellable,
    },
    pattern::{
        PatternRequest, REGION_CENTER, REGION_MID, REGION_RIM, prepared_grid_points,
        regions_of_hits,
    },
    prepared::PreparedEval,
    tone::{ToneAccumulator, ToneIlluminant, sink::ToneSink},
};
use crate::optics::{
    materials::GemMaterial,
    raytracer::{EnvironmentSource, camera::FACE_UP_PITCH},
};

/// Cells across the face of the grid the region lightness is traced on.
pub const REGION_LIGHTNESS_GRID: u16 = 40;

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
/// lightness is the face-up tone's `l_star` of the cells of one region alone, under
/// `environment`; a region that returns no light reads 0.
///
/// `None` when `cancelled` answered `true`, when the stone has no planes or closes no solid,
/// when `environment` gives white paper no light, and when a region has no value (it holds no
/// cell, or its tone is unavailable). The cells are split over at most `max_threads` workers
/// (`None` = the machine's parallelism), and the result is bit-identical for any thread count.
#[must_use]
pub fn evaluate_region_lightness_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<[f32; 3]> {
    region_lightness(false, stone, material, environment, max_threads, cancelled)
}

/// [`evaluate_region_lightness_finished`] on the grid shifted by half a cell in both directions,
/// for the comparison of the two grids.
///
/// No shown figure comes from here. The cells, and so the regions, are those of the shifted
/// pattern grid.
#[doc(hidden)]
#[must_use]
pub fn evaluate_region_lightness_shifted_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<[f32; 3]> {
    region_lightness(true, stone, material, environment, max_threads, cancelled)
}

/// [`evaluate_region_lightness_finished`] with the phase of the grid.
fn region_lightness(
    half_cell_shift: bool,
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<[f32; 3]> {
    // One preparation serves the trace, the regions and the tone: nothing is measured a second
    // time.
    let prepared = PreparedEval::new_finished(stone, material)?;
    if cancelled() {
        return None;
    }
    region_lightness_prepared(
        &prepared,
        half_cell_shift,
        material,
        environment,
        max_threads,
        cancelled,
    )
}

/// [`evaluate_region_lightness_finished`] on a stone the caller has already prepared.
fn region_lightness_prepared(
    prepared: &PreparedEval<'_>,
    half_cell_shift: bool,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<[f32; 3]> {
    let (sky, head) = metric_sky(&environment)?;
    let accumulators: [ToneAccumulator; 3] = std::array::from_fn(|_| prepared.tone_accumulator());
    let keeps_paths = accumulators[0].wants_principal_paths();
    // The one refusal left here is a stone without a solid, which has no view to read.
    let ledger = trace_pose_ledger_cancellable(
        prepared,
        (0.0, FACE_UP_PITCH),
        REGION_LIGHTNESS_GRID,
        half_cell_shift,
        max_threads,
        keeps_paths,
        cancelled,
    )
    .ok()??;
    if cancelled() {
        return None;
    }
    let regions = regions_of_ledger(prepared, &ledger);
    let folded = region_lightness_of(&ledger, &regions, &sky, head, accumulators);
    if cancelled() {
        return None;
    }
    region_readings(
        folded,
        material,
        ToneIlluminant::for_environment(environment),
    )
}

/// The pattern request whose cells the region lightness is read on.
const fn region_request(half_cell_shift: bool) -> PatternRequest {
    PatternRequest {
        grid: REGION_LIGHTNESS_GRID,
        rock_deg: [0.0; 3],
        rock_axes_deg: [0.0, 90.0],
        half_cell_shift,
    }
}

/// The region code of every cell of the table-up `ledger`, in cell order, from which cells'
/// rays meet the stone.
fn regions_of_ledger(prepared: &PreparedEval<'_>, ledger: &Ledger) -> Vec<u8> {
    let points = prepared_grid_points(prepared, &region_request(ledger.half_cell_shift()));
    regions_of_hits(ledger.cells.iter().map(|cell| cell.on_stone), &points)
}

/// Hands every cell of a ledger to the tone sink of its region.
struct RegionSink<'a> {
    grid: u16,
    /// One region code per cell, in cell order.
    regions: &'a [u8],
    sinks: [ToneSink; 3],
}

impl LedgerSink for RegionSink<'_> {
    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        paths: &[LeafPaths],
        facets: &[u16],
        unresolved: f32,
    ) {
        let at = usize::from(j) * usize::from(self.grid) + usize::from(i);
        if let Some(slot) = self.regions.get(at).copied().and_then(slot_of) {
            self.sinks[slot].cell(i, j, leaves, paths, facets, unresolved);
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}

/// Folds `ledger` into one accumulator per region under `sky` and `head`; `None` for a region
/// without a sample: no cell on the stone, or none that is finite.
fn region_lightness_of(
    ledger: &Ledger,
    regions: &[u8],
    sky: &Sky,
    head: Head,
    accumulators: [ToneAccumulator; 3],
) -> [Option<ToneAccumulator>; 3] {
    let mut sink = RegionSink {
        grid: ledger.grid,
        regions,
        sinks: accumulators
            .map(|accumulator| ToneSink::new(accumulator, sky.clone(), head, ledger.eye)),
    };
    ledger.replay(&mut sink);
    sink.sinks
        .map(|sink| (sink.samples() > 0).then(|| sink.into_accumulator()))
}

/// The `l_star` of the three regions; `None` when one of them has no value.
fn region_readings(
    folded: [Option<ToneAccumulator>; 3],
    material: &GemMaterial,
    illuminant: ToneIlluminant,
) -> Option<[f32; 3]> {
    // A region whose tone is unavailable (an invalid lighting spectrum, a missing side record)
    // makes the whole result unavailable: no region reads as a black swatch.
    let [first, second, third] = folded;
    Some([
        first?.l_star(material, illuminant)?,
        second?.l_star(material, illuminant)?,
        third?.l_star(material, illuminant)?,
    ])
}

#[cfg(test)]
mod observation_tests;

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use pleochroma_vault::test_designs::TestDesign;

    use super::{
        super::{
            ledger::{LeafKind, test_stones::library, trace_pose_ledger},
            pattern::{REGION_OFF_STONE, narrow},
        },
        *,
    };
    use crate::{
        color::body_color::try_body_color_from_spectra,
        geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
        optics::{
            absorption::{AbsorptionBand, AbsorptionTensor},
            materials::body_color::BODY_COLOR_PRESETS,
            raytracer::LightingPreset,
        },
        renderer::env_map::EnvironmentMap,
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
    /// of the ledger's leaves reach the tone, so the region lightness is finite and follows the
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

    /// The region lightness prepares the stone once (the pattern pass shares it).
    #[test]
    fn the_region_lightness_prepares_the_stone_once() {
        use super::super::prepared::PREPARES;
        let before = PREPARES.with(std::cell::Cell::get);
        let _ = lightness(&absorbing(), Some(1)).expect("not cancelled");
        assert_eq!(PREPARES.with(std::cell::Cell::get) - before, 1);
    }

    /// A leaf that leaves along `dir` with the energy 0.5 after the path `len`.
    fn leaf(dir: Vec3, len: f32, down_facing: bool) -> Leaf {
        Leaf {
            dir,
            weight: 0.5,
            exit_cos: 1.0,
            len,
            exit_facet: 0,
            reflections: 0,
            kind: LeafKind::Refracted,
            down_facing,
            ray: 0,
            guest: false,
            unsplit: false,
            path_start: 0,
            path_len: 0,
        }
    }

    /// A ledger of 2 x 2 cells seen along `+y`, the last one off the stone, with the region
    /// code of each.
    fn hand_ledger(cells: [Option<&[Leaf]>; 4]) -> (Ledger, [u8; 4]) {
        let mut ledger = crate::color::metrics::ledger::test_stones::table_up_ledger(2, 1.0, 1.0);
        for ((i, j), leaves) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().zip(cells) {
            match leaves {
                Some(leaves) => ledger.cell(i, j, leaves, &[], &[], 0.0),
                None => ledger.miss(i, j),
            }
        }
        let mut regions = [REGION_CENTER, REGION_MID, REGION_RIM, REGION_OFF_STONE];
        for (region, cell) in regions.iter_mut().zip(&ledger.cells) {
            if !cell.on_stone {
                *region = REGION_OFF_STONE;
            }
        }
        (ledger, regions)
    }

    /// The colorimetry's D65 without a display adaptation.
    const D65: ToneIlluminant = ToneIlluminant {
        preset: LightingPreset::Daylight,
        fallback_to_d65: true,
    };

    /// The accumulators the hand ledgers are folded into: with the half-width 1.1 the bins are
    /// 0.103125 wide, so the paths 1, 2 and 3 lie in the bins 9, 19 and 29, with the centres
    /// 0.9796875, 2.0109375 and 3.0421875.
    fn hand_accumulators() -> [ToneAccumulator; 3] {
        std::array::from_fn(|_| ToneAccumulator::new(1.1))
    }

    /// Fails when a region's leaves are not weighted by their light, a leaf without light
    /// changes a region, or a leaf lands in another region.
    ///
    /// Under the dome that fades with the cosine, the leaves of the center weigh
    /// `0.5 x 0.8 = 0.4` at the path 1 and `0.5 x 0.6 = 0.3` at the path 3.
    #[test]
    fn the_fold_weighs_a_leaf_by_its_light() {
        let band = AbsorptionBand::new(550.0, 200.0, 0.8);
        let mut material = GemMaterial::diamond();
        material.absorption = AbsorptionTensor::isotropic(vec![band]);
        material.absorption_path_scale = 1.0;

        let center = [
            leaf(Vec3::new(0.6, 0.8, 0.0), 1.0, false),
            leaf(Vec3::new(0.8, 0.6, 0.0), 3.0, false),
        ];
        // The second leaf leaves through the back and has no light.
        let mid = [leaf(Vec3::Y, 2.0, false), leaf(Vec3::Y, 3.0, true)];
        let rim = [leaf(Vec3::Y, 3.0, false)];
        let (ledger, regions) = hand_ledger([Some(&center), Some(&mid), Some(&rim), None]);
        let folded = region_lightness_of(
            &ledger,
            &regions,
            &Sky::fading_dome(),
            Head::none(),
            hand_accumulators(),
        );
        let got = region_readings(folded, &material, D65).expect("three values");

        let lightness_of = |paths: &[(f64, f64)]| {
            let total: f64 = paths.iter().map(|&(weight, _)| weight).sum();
            let transmittance = |lambda: f64| {
                let alpha = f64::from(band.evaluate(narrow(lambda)));
                let sum: f64 = paths
                    .iter()
                    .map(|&(weight, path)| weight * (-alpha * path).exp())
                    .sum();
                sum / total
            };
            try_body_color_from_spectra(transmittance, |l| D65.spectral_power(l), None)
                .expect("a sound spectrum")
                .lab[0]
        };
        let expected = [
            lightness_of(&[(0.4, 0.979_687_5), (0.3, 3.042_187_5)]),
            lightness_of(&[(1.0, 2.010_937_5)]),
            lightness_of(&[(1.0, 3.042_187_5)]),
        ];
        for (got, expected) in got.into_iter().zip(expected) {
            assert!(
                (f64::from(got) - expected).abs() < 1e-3,
                "{got} against {expected}"
            );
        }
        // Without the light the center would be the mean of its two paths.
        let unweighted = lightness_of(&[(0.5, 0.979_687_5), (0.5, 3.042_187_5)]);
        assert!((expected[0] - unweighted).abs() > 0.5, "{unweighted}");
    }

    /// Fails when a region without light reads as unavailable, a region without a cell
    /// reads as black, or a missing side record falls back to the histogram.
    #[test]
    fn a_dark_region_reads_zero_and_an_empty_one_has_no_value() {
        let material = absorbing();
        let dark = [leaf(Vec3::Y, 2.0, true)];
        let lit = [leaf(Vec3::Y, 2.0, false)];
        let (ledger, regions) = hand_ledger([Some(&dark), None, Some(&lit), None]);
        let fold = |accumulators| {
            region_lightness_of(
                &ledger,
                &regions,
                &Sky::even_dome(),
                Head::none(),
                accumulators,
            )
        };
        let folded = fold(hand_accumulators());
        let center = folded[0].as_ref().expect("the center has a cell");
        let seen = center.l_star(&material, D65).expect("measured");
        assert_eq!(seen.to_bits(), 0.0_f32.to_bits());
        assert!(folded[1].is_none(), "no cell in the mid region");
        assert_eq!(region_readings(folded, &material, D65), None);

        // Control: with a cell in every region the dark one reads 0 among two values.
        let (full, full_regions) = hand_ledger([Some(&dark), Some(&lit), Some(&lit), None]);
        let folded = region_lightness_of(
            &full,
            &full_regions,
            &Sky::even_dome(),
            Head::none(),
            hand_accumulators(),
        );
        let [center, mid, rim] = region_readings(folded, &material, D65).expect("three values");
        assert_eq!(center.to_bits(), 0.0_f32.to_bits());
        assert!(mid > 0.0 && rim > 0.0, "{mid} {rim}");

        // The ledger holds no side record, which a per-axis accumulator needs.
        let per_axis = std::array::from_fn(|_| ToneAccumulator::with_principal_paths(1.1));
        let folded = region_lightness_of(
            &full,
            &full_regions,
            &Sky::even_dome(),
            Head::none(),
            per_axis,
        );
        assert_eq!(region_readings(folded, &material, D65), None);
    }

    /// Fails when the leaves of one of the two rays of a birefringent stone do not reach
    /// their region, or a leaf without light does.
    #[test]
    fn a_birefringent_stone_feeds_both_of_its_rays() {
        let Some(planes) = library(TestDesign::ForFun) else {
            return;
        };
        let mut material = GemMaterial::sapphire();
        material.absorption = AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
            vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
        );
        let prepared =
            PreparedEval::new(StoneGeometry::planes_only(&planes), &material).expect("planes");
        let (sky, head) = metric_sky(&environment()).expect("white paper is lit");
        let ledger = trace_pose_ledger(
            &prepared,
            0.0,
            FACE_UP_PITCH,
            REGION_LIGHTNESS_GRID,
            Some(1),
            true,
        )
        .expect("traced");
        let lit: Vec<&Leaf> = ledger
            .leaves
            .iter()
            .filter(|leaf| {
                let light = sky.light(leaf, ledger.eye, ledger.eye, head);
                leaf.kind == LeafKind::Refracted && leaf.weight * light.seen > 0.0
            })
            .collect();
        for ray in [0, 1] {
            assert!(lit.iter().any(|leaf| leaf.ray == ray), "ray {ray}");
        }

        let regions = regions_of_ledger(&prepared, &ledger);
        let accumulators = std::array::from_fn(|_| prepared.tone_accumulator());
        let folded = region_lightness_of(&ledger, &regions, &sky, head, accumulators);
        let offers: usize = folded
            .iter()
            .flatten()
            .map(|accumulator| accumulator.principal_rays().len())
            .sum();
        assert_eq!(offers, lit.len());
    }

    /// Fails when the file takes a ray through the trace the ledger replaced.
    #[test]
    fn the_file_names_no_old_path_module() {
        let source = include_str!("pattern_tone.rs");
        for needle in [
            concat!("classify", "_ray"),
            concat!("MODE", "_WEIGHT"),
            concat!("ray", "_trace"),
        ] {
            assert!(!source.contains(needle), "{needle}");
        }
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

    /// Fails when an environment that gives white paper no light gets a lightness.
    #[test]
    fn an_environment_without_white_paper_gives_nothing() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let black = EnvironmentMap::uniform(16, 8, [0.0; 3]);
        let lit = EnvironmentMap::uniform(16, 8, [1.0; 3]);
        let run = |map: &EnvironmentMap| {
            evaluate_region_lightness_finished(
                stone(),
                &absorbing(),
                EnvironmentSource::hdr(map),
                Some(1),
                &|| false,
            )
        };
        assert_eq!(run(&black), None);
        assert!(run(&lit).is_some());
    }
}
