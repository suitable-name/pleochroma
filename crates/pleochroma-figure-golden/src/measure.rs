//! One stone's reading from its inputs, through the library's public figure entry points.

use glam::Vec3;
use pleochroma::{
    color::metrics::{
        DLineMetrics, FACE_GRID, FigurePoseProbe, FinishedStone, FireAndScintillation, Head,
        MetricsWanted, STANDARD_HEAD_DEG, Sky, evaluate_pose_list, evaluate_pose_list_with_probe,
        small_tilt::small_tilt_camera,
        sum_pose_figures, trace_pose_set,
    },
    geometry::{GpuFacetPlane, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

use crate::schema::{
    AZIMUTHS_DEG, FIGURES, Figure, Inputs, Material, Reading, TILTS_DEG, TiltPoint,
};

/// The planes of `inputs`.
#[must_use]
pub fn planes_of(inputs: &Inputs) -> Vec<GpuFacetPlane> {
    inputs
        .planes
        .iter()
        .map(|&[x, y, z, d]| GpuFacetPlane {
            normal: [x, y, z],
            d,
        })
        .collect()
}

/// The material `material` describes.
///
/// # Errors
///
/// A built-in name that the material table does not hold as such.
pub fn material_of(material: &Material) -> Result<GemMaterial, String> {
    let mut gem = if let Some(index) = material.index {
        GemMaterial::new_custom(&material.name, index, 0.0, 0.0, [0.0; 3])
    } else {
        GemMaterial::by_name(&material.name)
            .filter(|gem| gem.name == material.name)
            .ok_or_else(|| format!("no built-in material {}", material.name))?
    };
    gem.c_axis = Vec3::from_array(material.c_axis);
    Ok(gem)
}

/// What the stone of `inputs` gives, table-up and on the tilt points, under the standard sky
/// and head with figure model 2.
///
/// # Errors
///
/// The material is unknown, or a figure that the record holds was not measured.
pub fn measure(inputs: &Inputs) -> Result<Reading, String> {
    observe(inputs, false).map(|(reading, _)| reading)
}

pub(crate) struct PoseProbes {
    pub table_up: FigurePoseProbe,
    pub tilt: Vec<FigurePoseProbe>,
}

pub(crate) fn measure_probed(inputs: &Inputs) -> Result<(Reading, PoseProbes), String> {
    let (reading, probes) = observe(inputs, true)?;
    let probes = probes.ok_or_else(|| format!("{}: table-up mask was not measured", inputs.id))?;
    if probes.tilt.len() != reading.tilt.len() {
        return Err(format!("{}: one or more tilt masks were not measured", inputs.id));
    }
    Ok((reading, probes))
}

fn observe(inputs: &Inputs, probe: bool) -> Result<(Reading, Option<PoseProbes>), String> {
    let id = inputs.id.as_str();
    let planes = planes_of(inputs);
    let gem = material_of(&inputs.material)?;
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let (sky, head) = (Sky::standard(), Head::soft(STANDARD_HEAD_DEG));

    let pose = (0.0, FACE_UP_PITCH);
    let trace = trace_pose_set(stone, &gem, pose, FACE_GRID, MetricsWanted::ALL);
    let observed = sum_pose_figures(&trace, &sky, head);
    let coverage = observed.d_line.coverage;
    let d_line = observed
        .d_line
        .value
        .ok_or_else(|| format!("{id}: no d-line figures: {:?}", coverage.status))?;
    let fire = observed
        .fire_and_scintillation
        .value
        .ok_or_else(|| format!("{id}: no Fire and Scintillation"))?;
    let count = |n: usize| u32::try_from(n).map_err(|_| format!("{id}: {n} cells"));
    let cells = trace
        .zone_cells()
        .ok_or_else(|| format!("{id}: no traced cells"))?;
    let shares = d_line.aset;

    let poses: Vec<(f32, f32)> = AZIMUTHS_DEG
        .iter()
        .flat_map(|&azimuth| {
            TILTS_DEG
                .iter()
                .map(move |&tilt| small_tilt_camera(azimuth, tilt))
        })
        .collect();
    let tilted = if probe {
        evaluate_pose_list_with_probe(stone, &gem, &poses, FACE_GRID, (&sky, head))
    } else {
        evaluate_pose_list(stone, &gem, &poses, FACE_GRID, false, (&sky, head))
            .into_iter().map(|reading| (reading, None)).collect()
    };
    let mut tilt_probes = Vec::new();
    let names = AZIMUTHS_DEG
        .iter()
        .flat_map(|&azimuth| TILTS_DEG.iter().map(move |&tilt| (azimuth, tilt)));
    let tilt = names
        .zip(tilted)
        .map(|((azimuth_deg, tilt_deg), (observed, probe))| {
            tilt_probes.extend(probe);
            let coverage = observed.d_line.coverage;
            let values = observed.d_line.value.ok_or_else(|| {
                format!(
                    "{id}: no figures at {azimuth_deg}/{tilt_deg}: {:?}",
                    coverage.status
                )
            })?;
            Ok(TiltPoint {
                azimuth_deg,
                tilt_deg,
                on_stone: count(coverage.expected_samples)?,
                samples: count(coverage.valid_samples)?,
                brilliance_pct: values.brilliance_pct,
                windowing_pct: values.windowing_pct,
                extinction_pct: values.extinction_pct,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let probes = if probe {
        trace.figure_probe(&sky, head).map(|table_up| PoseProbes { table_up, tilt: tilt_probes })
    } else {
        None
    };
    Ok((Reading {
        on_stone: count(coverage.expected_samples)?,
        samples: count(coverage.valid_samples)?,
        figures: figures(id, &d_line, &fire)?,
        zone_shares: [
            shares.red_pct,
            shares.green_pct,
            shares.blue_pct,
            shares.leak_pct,
            shares.lost_pct,
        ],
        cells,
        tilt,
    }, probes))
}

/// The figures of [`FIGURES`], in its order.
fn figures(
    id: &str,
    d_line: &DLineMetrics,
    fire: &FireAndScintillation,
) -> Result<Vec<Figure>, String> {
    let absent = |name: &str| format!("{id}: {name} was not measured");
    let energy = d_line
        .active_energy
        .ok_or_else(|| absent("active energy"))?;
    let budget = d_line.budget.ok_or_else(|| absent("budget"))?;
    let looks = d_line.appearance.ok_or_else(|| absent("appearance"))?;
    let ladder = d_line.ladder.ok_or_else(|| absent("ladder"))?;
    let mut values = vec![
        d_line.brilliance_pct,
        energy.glare_pct,
        energy.brightness_pct,
        energy.head_shadow_pct,
        energy.unresolved_pct,
        budget.brilliance_pct,
        budget.glare_pct,
        budget.head_shadow_pct,
        budget.leak_pct,
        budget.dark_sky_pct,
        budget.unresolved_pct,
    ];
    values.extend(ladder.brilliance);
    values.extend(ladder.glare);
    values.extend(ladder.sky_brightness);
    values.extend([
        fire.fire_unpaired_pct
            .ok_or_else(|| absent("fire_unpaired_pct"))?,
        d_line.windowing_pct,
        d_line.extinction_pct,
        looks.lit_pct,
        looks.extinct_by_head_pct,
        d_line.aset.contrast,
        fire.fire_index,
        fire.scintillation_pct
            .ok_or_else(|| absent("scintillation_pct"))?,
        fire.rock_difference
            .ok_or_else(|| absent("rock_difference"))?,
        d_line.doubling_arcmin,
    ]);
    if values.len() != FIGURES.len() {
        return Err(format!(
            "{id}: {} figures read for {} names",
            values.len(),
            FIGURES.len()
        ));
    }
    Ok(FIGURES
        .iter()
        .zip(values)
        .map(|(&(name, kind), value)| Figure {
            name: name.to_owned(),
            unit: kind.unit().to_owned(),
            value,
        })
        .collect())
}
