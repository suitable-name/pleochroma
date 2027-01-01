//! Films only real controls and pointer inputs; never injects tutorial completion events.
use super::{pure_tables::output_path, viewport_overlays};
use crate::{
    debug_log::{debug_check, debug_check_with},
    director::Film,
    pacing,
    support::app::pump,
    targets::Spot,
};
use pleochroma_cut::{
    EditorModel, ExportModel, OpticalModel, PreferencesModel, SettingsModel, SolidPreviewModel,
    ViewportModel,
    harness_effects::{
        screen::Rect,
        seed_text::{SMALL_STILL_SIZE, optical_export::{self, LESSON_LAYERS}},
        video_rules::{
            ExportWait, export_wait,
            layers::{LayerPanel, OpticalLayer, switch_layer},
        },
    },
    harness_routes::{
        clear_area::{self, Markers},
        table::Key,
    },
};
use pleochroma::{optics::raytracer::LightingPreset, renderer::optical_overlay::OpticalPresentation};
use pleochroma_editor::{
    guide::viewing_events::{OPTICAL_DIAGNOSTICS_ENABLED, RENDER_EXPORT_OPENED},
    optical_view::{export::CompanionScene, status::{Status, text}},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

fn panel_control(
    film: &mut Film<'_>,
    label: &str,
    role: uiprobe::AccessibleRole,
) -> Result<Spot, String> {
    for _ in 0..20 {
        let view = film.view();
        let panel = view
            .root
            .query_descendants()
            .match_inherits("OpticalPanel")
            .find_first()
            .ok_or("Optical Diagnostics panel is not open")?;
        let scroll = panel
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
            .ok_or("Optical Diagnostics scroll view is missing")?;
        let clip = Spot::of(&scroll)
            .clipped_to(
                &Spot {
                    x: 0.0,
                    y: 0.0,
                    w: view.size.0,
                    h: view.size.1,
                    handle: None,
                },
                view.size,
            )
            .ok_or("Optical Diagnostics scroll view is outside the window")?;
        let found: Vec<_> = panel
            .query_descendants()
            .match_accessible_role(role)
            .find_all()
            .into_iter()
            .filter(|e| e.accessible_label().is_some_and(|s| s == label))
            .collect();
        if found.len() != 1 {
            return Err(format!(
                "OpticalPanel control {label:?} ({role:?}): expected one, found {}",
                found.len()
            ));
        }
        let target = Spot::of(&found[0]);
        if target
            .clipped_to(&clip, view.size)
            .is_some_and(|v| v.h >= target.h * 0.75 && v.w >= target.w * 0.75)
        {
            return Ok(target);
        }
        let delta = if target.y + target.h > clip.y + clip.h {
            -100.0
        } else {
            100.0
        };
        let safe = Spot {
            x: clip.x + 3.0,
            y: clip.h.mul_add(0.5, clip.y),
            w: 3.0,
            h: 3.0,
            handle: None,
        };
        film.wheel_over(&safe, delta)?;
    }
    Err(format!(
        "OpticalPanel control {label:?} did not become visible after bounded scrolling"
    ))
}

/// The accessible checked state of the panel's check box `label`.
fn box_checked(film: &Film<'_>, label: &str) -> Option<bool> {
    film.view()
        .root
        .query_descendants()
        .match_inherits("OpticalPanel")
        .find_first()
        .and_then(|panel| {
            panel
                .query_descendants()
                .match_accessible_role(uiprobe::AccessibleRole::Checkbox)
                .find_all()
                .into_iter()
                .find(|e| e.accessible_label().is_some_and(|s| s == label))
        })
        .and_then(|e| e.accessible_checked())
}

/// The Optical Diagnostics panel as the video works it.
struct Panel<'f, 'a> {
    film: &'f mut Film<'a>,
}

impl LayerPanel for Panel<'_, '_> {
    type Picture = slint::Image;

    fn wait_until_final(&mut self) -> bool {
        let ui = self.film.ui;
        pacing::wait_real(MAP_WAIT, || {
            let optical = ui.global::<OpticalModel>();
            optical.get_ready()
                && optical
                    .get_status()
                    .starts_with(text(Status::Ready, "").as_str())
        })
    }

    fn is_on(&self, layer: OpticalLayer) -> bool {
        let optical = self.film.ui.global::<OpticalModel>();
        match layer {
            OpticalLayer::Windowing => optical.get_windowing(),
            OpticalLayer::Extinction => optical.get_extinction(),
            OpticalLayer::Brilliance => optical.get_brilliance(),
            OpticalLayer::Fire => optical.get_fire(),
        }
    }

    fn picture(&self) -> slint::Image {
        self.film.ui.global::<OpticalModel>().get_image()
    }

    fn press(&mut self, layer: OpticalLayer) -> Result<(), String> {
        let label = layer.label();
        let target = panel_control(self.film, label, uiprobe::AccessibleRole::Checkbox)?;
        self.film.click_and_invoke(&target)?;
        let actual = self.is_on(layer);
        if box_checked(self.film, label).is_some_and(|value| value != actual) {
            return Err(format!(
                "{label:?} accessible checked state disagrees with model"
            ));
        }
        Ok(())
    }

    fn wait_for_new(&mut self, before: &slint::Image) -> bool {
        let ui = self.film.ui;
        pacing::wait_real(MAP_WAIT, || {
            let optical = ui.global::<OpticalModel>();
            optical.get_ready() && optical.get_image() != *before
        })
    }
}

const OPTICAL_BUTTON: &str = "Optical Diagnostics";

/// Why the toolbar button cannot be clicked: where the elements carrying its label sit against
/// the toolbar row and the window. The button is clipped past the row end or the window edge,
/// and it exists only in Path-Traced mode.
fn optical_button_report(film: &Film<'_>) -> String {
    let view = film.view();
    let viewport = film.ui.global::<pleochroma_cut::ViewportModel>();
    let view_mode = film.ui.global::<SolidPreviewModel>().get_view_mode();
    let row = view
        .root
        .query_descendants()
        .match_inherits("GemViewportToolbarActions")
        .find_first();
    let labelled: Vec<String> = row
        .iter()
        .flat_map(|row| row.query_descendants().find_all())
        .filter(|e| {
            e.accessible_label()
                .is_some_and(|text| text.starts_with("Optical"))
        })
        .map(|e| {
            let spot = Spot::of(&e);
            format!(
                "{:?} at ({:.0}, {:.0}) size {:.0} x {:.0}",
                e.accessible_label(),
                spot.x,
                spot.y,
                spot.w,
                spot.h
            )
        })
        .collect();
    let row_bounds = row.as_ref().map(|row| {
        let spot = Spot::of(row);
        format!(
            "({:.0}, {:.0}) size {:.0} x {:.0}",
            spot.x, spot.y, spot.w, spot.h
        )
    });
    format!(
        "control {OPTICAL_BUTTON:?} is not visible: view_mode={view_mode} (the button exists only in 1, Path-Traced, and 2, Solid + Path), previewing={}, window={:.0} x {:.0}, toolbar actions row={row_bounds:?}, elements labelled Optical*={labelled:?}",
        viewport.get_previewing(),
        view.size.0,
        view.size.1
    )
}

fn ensure_panel(film: &mut Film<'_>, wanted: bool) -> Result<(), String> {
    let current = film.ui.global::<OpticalModel>().get_panel_open();
    if current != wanted {
        // The toolbar re-lays out after a mode switch, a resize of the dock or the Previewing
        // badge appearing; give it a moment before calling the button missing.
        let found = pacing::wait_real(Duration::from_secs(3), || {
            !film
                .scoped_spots("GemViewportToolbarActions", OPTICAL_BUTTON)
                .is_empty()
        });
        if !found {
            return Err(optical_button_report(film));
        }
        let button = film.scoped_button("GemViewportToolbarActions", OPTICAL_BUTTON)?;
        film.click_and_invoke(&button)?;
    }
    let actual = film.ui.global::<OpticalModel>().get_panel_open();
    if actual != wanted {
        return Err(format!(
            "Optical Diagnostics toolbar readback was {actual}, wanted {wanted}"
        ));
    }
    Ok(())
}
/// How long a diagnostic map may take. Generous: the first map of a process waits for the first
/// beauty frame, which on a cold machine includes compiling the GPU tracer.
const MAP_WAIT: Duration = Duration::from_secs(120);

fn wait_map(film: &Film<'_>) -> Result<(), String> {
    if pacing::wait_real(MAP_WAIT, || {
        let optical = film.ui.global::<OpticalModel>();
        optical.get_enabled() && optical.get_ready()
    }) {
        Ok(())
    } else {
        Err("Matching optical map did not arrive".into())
    }
}

/// Finds deterministic points on the displayed map, in any area of the stone's picture that
/// nothing lies over (the diagnostics panel, the toolbar rows, the figures card, the chips and the
/// rest), nearest the middle first.
fn optical_hover_points(film: &Film<'_>) -> Result<Vec<(f32, f32)>, String> {
    let view = film.view();
    let viewport = view
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first()
        .ok_or("the viewport is missing for optical hover readback")?;
    let viewport = Spot::of(&viewport);
    let aspect = film.ui.global::<OpticalModel>().get_aspect();
    if !aspect.is_finite() || aspect <= 0.0 {
        return Err(format!("optical map has invalid display aspect {aspect}"));
    }
    let image_w = viewport.w.min(viewport.h * aspect);
    let image_h = image_w / aspect;
    let image_x = viewport.x + (viewport.w - image_w) / 2.0;
    let image_y = viewport.y + (viewport.h - image_h) / 2.0;
    if view
        .root
        .query_descendants()
        .match_inherits("OpticalPanel")
        .find_first()
        .is_none()
    {
        return Err("Optical Diagnostics panel is open in the model but not visible".into());
    }
    // Everything over the picture: the diagnostics panel, the figures card, the chips, the
    // banners, the toolbar controls, the hint bar, the Cut To strip and the guide panel.
    let mut overlays = clear_area::picture_covers(film.ui, Markers::Leave)?;
    // The toolbar rows, down to the lower edge of the controls in them (never the toolbar
    // element itself, which spans the whole viewport).
    let toolbar_bottom = viewport_overlays::toolbar_bottom(&view, &viewport)
        .ok_or("the viewport toolbar has no control in its top rows")?;
    overlays.push(Rect {
        x: viewport.x,
        y: viewport.y,
        w: viewport.w,
        h: toolbar_bottom + 8.0 - viewport.y,
    });
    // A grid over the displayed map, kept to the part of it that lies inside the viewport.
    let left = image_x.max(viewport.x);
    let right = (image_x + image_w).min(viewport.x + viewport.w);
    let top = image_y.max(viewport.y);
    let bottom = (image_y + image_h).min(viewport.y + viewport.h);
    let mut points = Vec::new();
    for y_fraction in [0.10_f32, 0.20, 0.30, 0.40, 0.50, 0.60, 0.70, 0.80, 0.90] {
        for x_fraction in [0.10_f32, 0.20, 0.30, 0.40, 0.50, 0.60, 0.70, 0.80, 0.90] {
            let point = (
                (right - left).mul_add(x_fraction, left),
                (bottom - top).mul_add(y_fraction, top),
            );
            if !overlays.iter().any(|rect| rect.grown(4.0).contains(point)) {
                points.push(point);
            }
        }
    }
    if points.is_empty() {
        return Err(format!(
            "Optical image has no area clear of its {} overlays (map {image_w:.0} x {image_h:.0} at ({image_x:.0}, {image_y:.0}), toolbar rows end at y {toolbar_bottom:.0})",
            overlays.len()
        ));
    }
    // Nearest the middle of the map first: the stone stands there, so the first points are the
    // likeliest to give a centre-ray hit.
    let middle = (f32::midpoint(left, right), f32::midpoint(top, bottom));
    points.sort_by(|a, b| {
        let from_middle = |p: &(f32, f32)| (p.0 - middle.0).hypot(p.1 - middle.1);
        from_middle(a).total_cmp(&from_middle(b))
    });
    points.truncate(24);
    Ok(points)
}

/// Searches a bounded image grid with real pointer moves and verifies the visible model readout.
fn read_optical_hover(film: &mut Film<'_>) -> Result<(), String> {
    let optical = film.ui.global::<OpticalModel>();
    if !optical.get_panel_open() || !optical.get_ready() {
        return Err("Optical hover readback requires the open panel and a ready map".into());
    }
    let points = optical_hover_points(film)?;
    let mut last = String::new();
    for point in points.iter().copied() {
        let previous = optical.get_hover_text().to_string();
        film.glide_to(point)?;
        pump(30);
        // A readout counts only when this point's own hover changed the text: a valid text left
        // from an earlier point is stale once the wait expires.
        let changed = pacing::wait_real(Duration::from_millis(300), || {
            optical.get_hover_text().as_str() != previous
        });
        last = optical.get_hover_text().to_string();
        let readout = crate::settle_rules::hover_readout_fresh(&previous, &last, changed);
        // A point without a centre-ray hit is part of the search, not a mismatch: the route takes
        // the first point that gives a full readout.
        debug_check_with(
            if readout {
                "optical hover text: a full centre-ray readout"
            } else {
                "optical hover text: search point without a full readout, next point"
            },
            &"a centre-ray readout with its exit and reflections",
            &last,
            true,
        );
        if readout {
            film.hold(Duration::from_secs(3))?;
            return Ok(());
        }
    }
    Err(format!(
        "No bounded optical hover point produced an entry, exit, and reflections readout ({} points; final text={last:?})",
        points.len()
    ))
}

/// Films step `step` of the optical diagnostics lesson.
pub(super) fn drive(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    match step {
        0 => {
            // The picture's Path-Traced pill; the diagnostics need the traced picture alone, so
            // a combined view is left for it.
            film.ensure_design_place()?;
            film.film_view_mode(1)?;
            let mode = film.ui.global::<SolidPreviewModel>().get_view_mode();
            if mode != 1 {
                return Err(format!(
                    "Path-Traced mode pill did not select mode 1; actual mode={mode}"
                ));
            }
            film.rec
                .caption("Path-Traced mode is active for optical diagnostics.");
            film.hold(pacing::RESULT_HOLD)?;
        }
        1 => {
            film.run_shared(Key::Event(OPTICAL_DIAGNOSTICS_ENABLED), step)?;
            wait_map(film)?;
        }
        2 => {
            let mut panel = Panel { film };
            switch_layer(&mut panel, OpticalLayer::Windowing, false)?;
            switch_layer(&mut panel, OpticalLayer::Extinction, true)?;
            panel.film.hold(pacing::RESULT_HOLD)?;
            switch_layer(&mut panel, OpticalLayer::Extinction, false)?;
            switch_layer(&mut panel, OpticalLayer::Brilliance, true)?;
            panel.film.hold(pacing::RESULT_HOLD)?;
            switch_layer(&mut panel, OpticalLayer::Fire, true)?;
            panel.film.hold(pacing::RESULT_HOLD)?;
        }
        _ => return drive_orbit_and_export(film, step),
    }
    Ok(())
}

/// Films the steps of the lesson after the layers: the camera orbit and the diagnostic export.
fn drive_orbit_and_export(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    match step {
        3 => {
            ensure_panel(film, false)?;
            if film.ui.global::<OpticalModel>().get_panel_open() {
                return Err(
                    "Optical Diagnostics panel did not close before the camera orbit".into(),
                );
            }
            let start = clear_area::drag_start(film.ui, (50.0, 15.0))?;
            let orbit = film.settlement_start();
            film.gesture(start, (start.0 + 50.0, start.1 + 15.0), None)?;
            film.settle_solve_and_render(orbit, crate::settle_rules::SettleNeed::Render)?;
            wait_map(film)?;
            ensure_panel(film, true)?;
            if !film.ui.global::<OpticalModel>().get_panel_open() {
                return Err(
                    "Optical Diagnostics panel did not reopen after the camera orbit".into(),
                );
            }
            // The orbit invalidates and replaces the map. Re-query the viewport geometry only
            // after that map is ready and the overlay panel has been mounted again.
            wait_map(film)?;
            read_optical_hover(film)?;
        }
        4 => film_diagnostic_export(film, step)?,
        _ => return Err("Unknown optical tutorial step".into()),
    }
    Ok(())
}

/// Films the export of the diagnostic picture with its legend and waits for the files or for
/// the reason they will not come.
fn film_diagnostic_export(film: &mut Film<'_>, step: usize) -> Result<(), String> {
    ensure_panel(film, false)?;
    film.film_render_route(RENDER_EXPORT_OPENED, step)?;
    film.rec.caption(
        "This recording exports a small picture, so that it ends quickly. Your export has the size you choose.",
    );
    film.press_label("Include Optical Diagnostics (4 Samples/Pixel)")?;
    let ui = film.ui;
    let export = ui.global::<ExportModel>();
    let [width, height] = SMALL_STILL_SIZE;
    let size = [export.get_custom_width(), export.get_custom_height()].map(|pixels| u32::try_from(pixels).ok());
    debug_check("export custom dimensions", &[Some(width), Some(height)], &size);
    if size != [Some(width), Some(height)] || export.get_selected_size_preset() != 2 {
        return Err(format!(
            "the export dialog does not have the requested {width} x {height} custom size: {size:?}"
        ));
    }
    if export.get_engine_index() != 0 || export.get_selected_color_space_index() != 0
        || export.get_fanout_selected_count() != 0 || !export.get_is_open()
    {
        return Err("The lesson did not request one Path-Traced sRGB still.".into());
    }
    let viewport = ui.global::<ViewportModel>();
    let material = viewport.get_traced_material_name();
    if material.is_empty() {
        return Err("The requested still has no traced material.".into());
    }
    let (scene, pose) = companion_request(ui, material.as_str())?;
    let folder = output_path(&film.id, "optical");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    if std::fs::read_dir(&folder)
        .map_err(|e| e.to_string())?
        .next()
        .is_some()
    {
        return Err("Tutorial output folder must be empty".into());
    }
    if export.get_has_error() {
        return Err("the export dialog shows an error before the export starts".into());
    }
    let initial_status = export.get_status_message();
    pleochroma_cut::harness_support::queue_picker_path(folder.clone());
    film.press_label("Start Export")?;
    let mut seen = ExportWait::Running;
    let ended = pacing::wait_real(Duration::from_secs(120), || {
        let status = export.get_status_message();
        let completed = status != initial_status && status.starts_with("Exported to ");
        seen = export_wait(completed, export.get_is_exporting(), export.get_has_error());
        seen != ExportWait::Running
    });
    // A refused start leaves the answer unused, so this comes before the result.
    if pleochroma_cut::harness_support::pending_picker_answers() != 0 {
        return Err("Diagnostic export did not consume its folder picker answer".into());
    }
    let status = film
        .cfg
        .safe_text(&export.get_status_message(), "the export status");
    if !ended {
        return Err(format!(
            "Diagnostic PNG and companion legend did not complete: {status}"
        ));
    }
    if seen == ExportWait::Failed {
        return Err(format!("the diagnostic export failed: {status}"));
    }
    optical_export::verify(&folder, export.get_status_message().as_str(), &scene, pose)
}

fn companion_request<'a>(ui: &pleochroma_cut::MainWindow, material: &'a str)
    -> Result<(CompanionScene<'a>, [f32; 2]), String>
{
    let optical = ui.global::<OpticalModel>();
    let style = OpticalPresentation {
        layers: [optical.get_windowing(), optical.get_extinction(), optical.get_brilliance(), optical.get_fire()],
        opacity: optical.get_opacity(),
        map_mode: optical.get_map_mode(),
        high_contrast: ui.global::<PreferencesModel>().get_high_contrast(),
        scintillation: optical.get_scintillation(),
    };
    if !optical.get_include_still() || style.layers != LESSON_LAYERS || style.map_mode || style.scintillation {
        return Err("The lesson did not request the demonstrated Brilliance and Fire layers for the still.".into());
    }
    let (yaw, pitch, distance) = pleochroma_cut::harness_support::camera_pose();
    let settings = ui.global::<SettingsModel>();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let scene = CompanionScene {
        optical_diagnostics: Some(style),
        material_name: material,
        lighting_preset: LightingPreset::from_index(viewport.get_selected_lighting_index()),
        has_hdr: settings.get_env_map_loaded(),
        head_shadow_deg: settings.get_head_shadow_deg(),
        distance,
        frosted: settings.get_girdle_frosted() || editor.get_tiers().iter().any(|tier| !tier.frosting_text.is_empty()),
        energy_computed: true,
    };
    Ok((scene, [yaw, pitch]))
}
