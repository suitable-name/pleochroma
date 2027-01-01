//! A still's optical diagnostics picture: the banded pass, the legend, the composed image and
//! the companion text.

use std::rc::Rc;

use pleochroma::{
    color::metrics::OpticalImage, optics::raytracer::LightingPreset,
    render_setup::encode_png_with_icc,
};
use pleochroma_editor::optical_view::{
    export::{CompanionScene, companion_text as editor_companion_text},
    legend::draw_legend,
};
use pleochroma_web_core::{
    display::export_color_space,
    optical_export::{self, ExportBand},
    render_lease::Borrower,
    still_queue::record::{StillOptical, StillScene},
};

use super::{RUNS, RunError, StillOutput, finish, set_status, take_run_pass, with_run};
use crate::{app::Ctx, render::optical};

/// Samples per pixel of a still's optical diagnostics pass (the desktop's export pass).
const OPTICAL_EXPORT_SAMPLES: u32 = 4;

/// The diagnostics pass of one run: the decoded picture, the bands not yet traced and the
/// band in flight.
pub(super) struct Pass {
    /// The decoded picture (`width * height * 4` RGBA bytes) the bands draw onto.
    rgba: Vec<u8>,
    /// The bands of the pass in picture order (see `optical_export::bands`).
    bands: Vec<ExportBand>,
    /// The index in `bands` of the band in flight.
    band: usize,
    /// The render serial of the band in flight.
    pub(super) serial: u64,
    /// Whether every band drawn so far came with its energies. A band that crossed the
    /// worker wire does not.
    energy_computed: bool,
}

/// Starts the pass: decodes the finished PNG, plans the bands and posts the first one. The run
/// still holds the render lease, so the Workers hold its scene.
pub(super) fn start(ctx: &Ctx, borrower: Borrower, run: u64, png: &[u8]) {
    let Some(scene) = with_run(borrower, run, |run| Rc::clone(&run.scene)) else {
        return;
    };
    let requested =
        plan(&scene, png).and_then(|pass| request_band(ctx, borrower, run, &scene, pass));
    if let Err(error) = requested {
        finish(ctx, borrower, run, Err(RunError::Failed(error)));
    }
}

fn plan(scene: &StillScene, png: &[u8]) -> Result<Pass, String> {
    let (width, height) = (scene.spec.width, scene.spec.height);
    Ok(Pass {
        bands: optical_export::bands(width, height)?,
        rgba: decode_png_rgba(png, width, height)?,
        band: 0,
        serial: 0,
        energy_computed: true,
    })
}

/// Posts the band in flight at the picture's size with 4 samples and keeps the pass under its
/// new serial.
fn request_band(
    ctx: &Ctx,
    borrower: Borrower,
    run: u64,
    scene: &StillScene,
    mut pass: Pass,
) -> Result<(), String> {
    let Some(pool) = crate::workers::existing() else {
        return Err("the render workers are gone".to_owned());
    };
    let (Some(band), Some(still)) = (pass.bands.get(pass.band).copied(), &scene.optical) else {
        return Err("Invalid diagnostic export dimensions".to_owned());
    };
    let serial = optical::next_serial();
    let camera = [still.pose[0], still.pose[1], still.distance, 0.0, 0.0, 0.0];
    let channels = (still.layers[3], still.scintillation);
    pool.render().request_optical_region(
        serial,
        camera,
        [scene.spec.width, scene.spec.height],
        band.region(scene.spec.width),
        OPTICAL_EXPORT_SAMPLES,
        channels,
    )?;
    pass.serial = serial;
    let (done, total) = (pass.band, pass.bands.len().max(1));
    with_run(borrower, run, |run| run.pass = Some(pass));
    set_status(
        ctx,
        borrower,
        run,
        "Drawing Optical Diagnostics...",
        done as f32 / total as f32,
    );
    Ok(())
}

/// Whether `serial` names the diagnostics band a run is waiting for.
pub fn wants_optical(serial: u64) -> bool {
    RUNS.with(|runs| {
        runs.borrow()
            .iter()
            .any(|run| run.pass.as_ref().is_some_and(|pass| pass.serial == serial))
    })
}

/// The render pool's answer to one band: draws it onto its rows and asks for the next one, or
/// ends the run with the finished picture and its companion text.
pub fn on_optical(ctx: &Ctx, serial: u64, result: Result<OpticalImage, String>) {
    let Some((borrower, run, mut pass, scene)) = take_run_pass(serial) else {
        return;
    };
    let outcome = compose(&scene, &mut pass, result).and_then(|()| {
        pass.band += 1;
        if pass.band < pass.bands.len() {
            request_band(ctx, borrower, run, &scene, pass).map(|()| None)
        } else {
            assemble(&scene, &mut pass).map(Some)
        }
    });
    match outcome {
        Ok(None) => {}
        Ok(Some((png, companion))) => {
            let Some((seconds, solve_warning)) = with_run(borrower, run, |run| {
                (run.seconds, run.solve_warning.clone())
            }) else {
                return;
            };
            let output = StillOutput {
                png,
                companion: Some(companion),
                seconds,
                solve_warning,
            };
            finish(ctx, borrower, run, Ok(output));
        }
        Err(error) => finish(ctx, borrower, run, Err(RunError::Failed(error))),
    }
}

fn compose(
    scene: &StillScene,
    pass: &mut Pass,
    result: Result<OpticalImage, String>,
) -> Result<(), String> {
    let map = result?;
    pass.energy_computed &= map.energy_computed;
    let (Some(band), Some(still)) = (pass.bands.get(pass.band).copied(), &scene.optical) else {
        return Err("Invalid diagnostic export dimensions".to_owned());
    };
    optical_export::compose_band(
        &mut pass.rgba,
        scene.spec.width,
        scene.spec.height,
        &map,
        still.presentation(),
        export_color_space(scene.color_space),
        band,
    )
}

/// The legend goes on the assembled picture, once, from the style the companion text reads;
/// then the picture is encoded again with its color space's profile.
fn assemble(scene: &StillScene, pass: &mut Pass) -> Result<(Vec<u8>, String), String> {
    let Some(still) = &scene.optical else {
        return Err("Invalid diagnostic export dimensions".to_owned());
    };
    let (width, height) = (scene.spec.width, scene.spec.height);
    let color_space = export_color_space(scene.color_space);
    draw_legend(
        &mut pass.rgba,
        [width, height],
        still.presentation(),
        color_space,
        pass.energy_computed,
    )?;
    let png = encode_png_with_icc(&pass.rgba, width, height, color_space)?;
    Ok((png, companion_text(scene, still, pass.energy_computed)))
}

/// The RGBA pixels of `png`, checked against the picture's size.
fn decode_png_rgba(png: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let decoded = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|error| format!("Could not read the exported picture back: {error}"))?;
    if decoded.width() != width || decoded.height() != height {
        return Err(format!(
            "The exported picture is {} x {}, not {width} x {height}.",
            decoded.width(),
            decoded.height()
        ));
    }
    Ok(decoded.into_rgba8().into_raw())
}

/// The desktop's companion text: `optical_view::export::companion_text` for the frozen scene
/// and pose.
fn companion_text(scene: &StillScene, still: &StillOptical, energy_computed: bool) -> String {
    let style = still.presentation();
    let facts = CompanionScene {
        optical_diagnostics: Some(style),
        material_name: &still.material_name,
        lighting_preset: LightingPreset::from_index(still.lighting_preset),
        has_hdr: still.light.into(),
        head_shadow_deg: still.head_shadow_deg,
        distance: still.distance,
        frosted: still.surfaces.into(),
        energy_computed,
    };
    editor_companion_text(
        &facts,
        Some(still.pose),
        scene.spec.width,
        scene.spec.height,
        style,
    )
}
