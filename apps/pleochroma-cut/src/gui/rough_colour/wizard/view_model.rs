//! Pushes the wizard's state into the Slint window.
//!
//! Every choice of a list is owned by the state and written back from it; the number fields are
//! written by [`push_typed`] only, and only when a field shows another number than the state
//! holds.

mod fields;
mod slot_rows;
#[cfg(test)]
mod count_tests;
#[cfg(test)]
mod list_tests;
#[cfg(test)]
mod window_tests;

pub use fields::{push_typed, push_zones, typed_texts};
use slot_rows::slots;

use super::{
    checklist::{CHECKLIST, CHECKLIST_TITLE, report_lines},
    compare::{TextRow, chip_rows, lovo_rows, model_rows, warning_rows, zoned_prompt},
    host::{Host, set_error},
    picture_jobs::CompareJob,
    raster::{FLAG_COLOURS, Rgba},
    state::State,
    steps::{MIN_VIEWS, Step, TOO_FEW_VIEWS, blocker, closed_reason, reachable_all},
    typed,
    zone_rows::ShapeKind,
};
use crate::{
    CanvasMarker, ChipItem, LegendRow, ReportRow, ViewRow,
    gui::{
        model_sync::{push_rows, set_options},
        thread_start::refusal_sentence,
    },
};
use pleochroma::color::led::LedKind;
use pleochroma_cut_core::rough_plan::photometry::flag;
use pleochroma_editor::material_reference::text::count_text;
use slint::{Color, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::{fmt::Write as _, path::Path};

/// A Slint image from a raster.
#[must_use]
pub fn to_image(raster: &Rgba) -> Image {
    if raster.is_empty() {
        return Image::default();
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(
        u32::try_from(raster.width).unwrap_or(1),
        u32::try_from(raster.height).unwrap_or(1),
    );
    buffer
        .make_mut_slice()
        .copy_from_slice(bytemuck::cast_slice(&raster.data));
    crate::bridge::pixel_buffer::rgba_image(buffer)
}

fn strings(items: Vec<String>) -> Vec<SharedString> {
    items.into_iter().map(SharedString::from).collect()
}

fn rows(items: Vec<TextRow>) -> Vec<ReportRow> {
    items
        .into_iter()
        .map(|r| ReportRow {
            text: r.text.into(),
            warn: r.warn,
        })
        .collect()
}

fn plain(items: Vec<String>) -> Vec<TextRow> {
    items
        .into_iter()
        .map(|text| TextRow { text, warn: false })
        .collect()
}

fn to_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The name of `path` without its folders; the path itself when it has no name.
fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The name of a chosen file and its whole path, both empty without one.
fn file_texts(file: Option<&Path>) -> (String, String) {
    file.map_or_default(|path| (file_name(path), path.display().to_string()))
}

/// The words for the camera and backlight lists.
pub const CAMERA_NAMES: [&str; 3] = [
    "sRGB Fallback (Least Certain)",
    "Measured Curves (CSV)",
    "Reference Filter Set",
];
/// The backlight choices.
pub const BACKLIGHT_NAMES: [&str; 3] = [
    "Find from the White Frame",
    "A CIE LED Kind",
    "Measured Spectrum (CSV)",
];

/// How many faces of the rough are painted as polished windows.
fn windows_text(count: usize) -> String {
    match count {
        1 => "1 face is painted as a polished window.".to_owned(),
        n => format!("{n} faces are painted as polished windows."),
    }
}

/// Sets the lists and hints that never change, once, when the window is made.
pub fn push_constants(host: &Host) {
    let list = |items: Vec<String>| ModelRc::new(VecModel::from(strings(items)));
    let w = &host.window;
    w.set_step_titles(list(
        Step::ALL.iter().map(|s| s.title().to_owned()).collect(),
    ));
    w.set_checklist_title(CHECKLIST_TITLE.into());
    w.set_checklist(list(CHECKLIST.iter().map(ToString::to_string).collect()));
    w.set_camera_names(list(
        CAMERA_NAMES.iter().map(ToString::to_string).collect(),
    ));
    w.set_backlight_names(list(
        BACKLIGHT_NAMES.iter().map(ToString::to_string).collect(),
    ));
    w.set_led_names(list(
        LedKind::ALL.iter().map(|k| k.name().to_owned()).collect(),
    ));
    w.set_shape_names(list(
        ShapeKind::ALL.iter().map(|k| k.name().to_owned()).collect(),
    ));
    w.set_iterations_hint(typed::iterations_hint().into());
    w.set_edge_band_hint(typed::edge_band_hint().into());
}

/// Pushes everything.
pub fn push_all(host: &Host) {
    push_rig(host);
    push_slots(host);
    push_calibration(host);
    push_inputs(host);
    push_question(host);
}

/// Shows everything that depends on the inputs of the fit: which steps are open, the views, the
/// picture, masks, windows and zones, the comparison and the Accept step.
pub fn push_inputs(host: &Host) {
    push_inputs_with(host, true);
}

/// [`push_inputs`], with the number fields only when `fields`: after a refusal the refused text
/// stays.
pub fn push_inputs_with(host: &Host, fields: bool) {
    push_steps(host);
    push_views(host);
    push_canvas(host);
    push_masks(host);
    push_surfaces(host);
    fields::push_zone_list(host);
    fields::push_params(host, fields);
    push_compare(host);
    push_accept(host);
    if fields {
        push_typed(host);
    }
}

/// Applies `change` to the state and shows what follows from it: the one way to edit an input of
/// the fit from a handler.
pub fn change_inputs<T>(host: &Host, change: impl FnOnce(&mut State) -> T) -> T {
    let result = change(&mut host.state.borrow_mut());
    push_inputs(host);
    result
}

/// Shows the open question, or closes the card.
pub fn push_question(host: &Host) {
    let text = {
        let state = host.state.borrow();
        state.question.as_ref().map(|q| q.text(&state))
    };
    let w = &host.window;
    w.set_question_open(text.is_some());
    let (heading, message, accept, keep) =
        text.map_or_default(|t| (t.heading, t.message, t.accept, t.keep));
    w.set_question_heading(heading.into());
    w.set_question_text(message.into());
    w.set_question_accept(accept.into());
    w.set_question_keep(keep.into());
}

pub fn push_steps(host: &Host) {
    let (facts, step) = {
        let state = host.state.borrow();
        (state.facts(), state.step)
    };
    let ok = reachable_all(&facts);
    let next_hint = Step::ALL
        .get(step.index() + 1)
        .map_or_else(String::new, |next| {
            blocker(*next, &facts).map_or_else(|| format!("Next: {}.", next.title()), str::to_owned)
        });
    let reasons: Vec<SharedString> = Step::ALL
        .iter()
        .map(|&each| closed_reason(each, &facts).into())
        .collect();
    let w = &host.window;
    w.set_step(to_i32(step.index()));
    push_rows(&w.get_step_ok(), ok.to_vec(), |new| w.set_step_ok(new));
    push_rows(&w.get_step_reasons(), reasons, |new| w.set_step_reasons(new));
    w.set_next_hint(next_hint.into());
}

pub fn push_rig(host: &Host) {
    let (names, index, align) = {
        let state = host.state.borrow();
        let align = if state.rig().is_none() {
            "No camera rig yet. Press Locate... to create one.".to_owned()
        } else if state.view_count() < MIN_VIEWS {
            TOO_FEW_VIEWS.to_owned()
        } else if state.aligned() {
            "The mesh is aligned to this rig. Continue with the photos.".to_owned()
        } else if state.alignment.is_some() {
            "The locate window's alignment belongs to another rig or rough. Align the mesh to this rig there (Locate Inclusion from Photos, step 2).".to_owned()
        } else if state.context.is_none() {
            "The Rough Planner has no mesh rough.".to_owned()
        } else {
            "The mesh is not aligned to the rig yet. Open Locate..., load the stone photos, outline the stone in two views and press Align Mesh to Rig.".to_owned()
        };
        (
            crate::locate_io::rig_store::names(&state.rigs),
            state.rig_index.map_or(-1, to_i32),
            align,
        )
    };
    let w = &host.window;
    set_options(&w.get_rig_names(), &strings(names), |new| {
        w.set_rig_names(new);
    });
    w.set_rig_index(index);
    w.set_align_text(align.into());
}

pub fn push_slots(host: &Host) {
    let (slots, lines) = {
        let state = host.state.borrow();
        let slots = slots(&state);
        let mut lines = Vec::new();
        for p in state.prepared.iter().flatten() {
            for line in report_lines(&p.name, &p.consistency) {
                lines.push(TextRow {
                    text: line,
                    warn: true,
                });
            }
        }
        (slots, lines)
    };
    let w = &host.window;
    push_rows(&w.get_slots(), slots, |new| w.set_slots(new));
    push_rows(&w.get_consistency_rows(), rows(lines), |new| {
        w.set_consistency_rows(new);
    });
}

pub fn push_calibration(host: &Host) {
    let (camera_index, camera_file, backlight_index, backlight_file, led_index, lines) = {
        let state = host.state.borrow();
        let (ci, cf) = (state.camera.list_index(), file_texts(state.camera.file()));
        let (bi, bf) = (
            state.backlight.list_index(),
            file_texts(state.backlight.file()),
        );
        let led = LedKind::ALL
            .iter()
            .position(|k| *k == state.led)
            .unwrap_or(0);
        let notes = state
            .calibration
            .as_ref()
            .map_or_default(|c| plain(c.notes.clone()));
        (ci, cf, bi, bf, led, notes)
    };
    let w = &host.window;
    w.set_camera_index(camera_index);
    w.set_camera_file_text(camera_file.0.into());
    w.set_camera_file_path(camera_file.1.into());
    w.set_backlight_index(backlight_index);
    w.set_backlight_file_text(backlight_file.0.into());
    w.set_backlight_file_path(backlight_file.1.into());
    w.set_led_index(to_i32(led_index));
    push_rows(&w.get_calibration_rows(), rows(lines), |new| {
        w.set_calibration_rows(new);
    });
}

pub fn push_views(host: &Host) {
    let views: Vec<ViewRow> = {
        let state = host.state.borrow();
        (0..state.view_count())
            .map(|v| ViewRow {
                name: state.view_name(v).into(),
                status: state
                    .prepared
                    .get(v)
                    .and_then(Option::as_ref)
                    .map_or_else(
                        || "not prepared".to_owned(),
                        |p| {
                            let origin = if p.is_cached() {
                                ", from the saved plan's cache"
                            } else {
                                ""
                            };
                            format!("{:.0} % usable{origin}", p.usable_fraction() * 100.0)
                        },
                    )
                    .into(),
                active: v == state.active_view,
            })
            .collect()
    };
    let w = &host.window;
    push_rows(&w.get_view_rows(), views, |new| w.set_view_rows(new));
}

pub fn push_canvas(host: &Host) {
    let (image, size, markers) = {
        let mut state = host.state.borrow_mut();
        let image = state.canvas_image();
        let markers: Vec<CanvasMarker> = match (state.step, state.active_prepared()) {
            (Step::Fit, Some(p)) => {
                let (w, h, grid) = (p.grid.width as f64, p.grid.height as f64, p.grid);
                state
                    .marks
                    .views
                    .get(state.active_view)
                    .map_or_default(|points| {
                        points
                            .iter()
                            .enumerate()
                            .map(|(i, q)| {
                                let (across, down) = (
                                    pleochroma::cast::f64_to_f32(
                                        ((q[0] - grid.origin[0]) / grid.scale) / w,
                                    ),
                                    pleochroma::cast::f64_to_f32(
                                        ((q[1] - grid.origin[1]) / grid.scale) / h,
                                    ),
                                );
                                CanvasMarker {
                                    fx: across,
                                    fy: down,
                                    kind: 0,
                                    label: (i + 1).to_string().into(),
                                }
                            })
                            .collect()
                    })
            }
            _ => Vec::new(),
        };
        (
            image,
            state
                .active_prepared()
                .map(|p| (p.grid.width, p.grid.height)),
            markers,
        )
    };
    let w = &host.window;
    if let (Some(image), Some((width, height))) = (image, size) {
        w.set_photo(to_image(&image));
        w.set_image_w(to_i32(width));
        w.set_image_h(to_i32(height));
        w.set_has_photo(true);
    } else {
        w.set_photo(Image::default());
        w.set_image_w(1);
        w.set_image_h(1);
        w.set_has_photo(false);
    }
    push_rows(&w.get_markers(), markers, |new| w.set_markers(new));
    request_outlines(host);
}

/// Asks the worker for the outlines the Fit step lacks.
fn request_outlines(host: &Host) {
    let job = host.state.borrow_mut().outline_request();
    let Some(job) = job else {
        return;
    };
    let started = host.pictures.borrow().outlines(job);
    if let Err(error) = started {
        host.state.borrow_mut().withdraw_outline_request();
        set_error(
            host,
            &refusal_sentence("The outlines of the zones could not be drawn", &error),
        );
    }
}

/// The mask legend, in drawing order; the holder row only when `holder` is set.
fn legend_rows(holder: bool) -> Vec<LegendRow> {
    FLAG_COLOURS
        .iter()
        .filter(|(bit, _, _)| holder || *bit != flag::HOLDER)
        .map(|(_, c, name)| LegendRow {
            name: (*name).into(),
            swatch: Color::from_rgb_u8(c[0], c[1], c[2]),
        })
        .collect()
}

pub fn push_masks(host: &Host) {
    let text = {
        let state = host.state.borrow();
        state
            .active_prepared()
            .map_or_else(String::new, super::work::PreparedView::mask_note)
    };
    let holder = host
        .state
        .borrow()
        .active_prepared()
        .is_some_and(super::work::PreparedView::holder_shown);
    let legend = legend_rows(holder);
    let w = &host.window;
    w.set_mask_text(text.into());
    push_rows(&w.get_legend(), legend, |new| w.set_legend(new));
}

pub fn push_surfaces(host: &Host) {
    let (text, surface) = {
        let state = host.state.borrow();
        (windows_text(state.windows.len()), state.surface.index())
    };
    host.window.set_windows_text(text.into());
    host.window.set_surface_index(surface);
}

pub fn push_compare(host: &Host) {
    let zoom = u32::try_from(host.window.get_compare_zoom()).unwrap_or(1);
    let job = host.state.borrow_mut().compare_request();
    if let Some(job) = job {
        ask_compare(host, job);
    }
    let (images, line, fit_texts) = {
        let state = host.state.borrow();
        let names: Vec<String> = (0..state.view_count())
            .map(|v| state.view_name(v))
            .collect();
        let texts = state.fit_output().map(|f| {
            (
                f.fit
                    .lovo
                    .as_ref()
                    .map_or_else(Vec::new, |l| lovo_rows(l, &names)),
                model_rows(&f.fit.comparison),
                chip_rows(&f.fit),
                warning_rows(&f.fit),
                zoned_prompt(&f.fit).unwrap_or_default(),
            )
        });
        (state.compare_images(zoom), state.compare_line(), texts)
    };
    let w = &host.window;
    if let Some((photo, render, heat)) = images {
        w.set_compare_photo(to_image(&photo));
        w.set_compare_render(to_image(&render));
        w.set_compare_heat(to_image(&heat));
    } else {
        w.set_compare_photo(Image::default());
        w.set_compare_render(Image::default());
        w.set_compare_heat(Image::default());
    }
    w.set_compare_stats(line.into());
    let (lovo, models, chips, warns, prompt) = fit_texts.unwrap_or_default();
    push_rows(&w.get_lovo_rows(), rows(lovo), |new| w.set_lovo_rows(new));
    push_rows(&w.get_model_rows(), rows(models), |new| {
        w.set_model_rows(new);
    });
    let chips: Vec<ChipItem> = chips
        .into_iter()
        .map(|c| ChipItem {
            label: c.label.into(),
            swatch: Color::from_rgb_u8(c.srgb[0], c.srgb[1], c.srgb[2]),
            text: c.text.into(),
        })
        .collect();
    push_rows(&w.get_chips(), chips, |new| w.set_chips(new));
    push_rows(&w.get_warning_rows(), rows(warns), |new| {
        w.set_warning_rows(new);
    });
    w.set_zoned_prompt(prompt.into());
}

/// Hands a Compare request to the worker. A request no worker will answer is taken back.
fn ask_compare(host: &Host, job: CompareJob) {
    let (epoch, view) = (job.epoch, job.view);
    let asked = host.pictures.borrow().compare(job);
    match asked {
        Ok(Some((epoch, view))) => host.state.borrow_mut().withdraw_compare(epoch, view),
        Ok(None) => {}
        Err(error) => {
            host.state.borrow_mut().withdraw_compare(epoch, view);
            set_error(
                host,
                &refusal_sentence("The comparison of this view could not be made", &error),
            );
        }
    }
}

pub fn push_accept(host: &Host) {
    let (text, can) = accept_state(&host.state.borrow());
    host.window.set_accept_text(text.into());
    host.window.set_can_accept(can);
    host.window
        .set_reload_offered(host.state.borrow().reload_offered());
}

/// The Accept step's sentence and whether Accept is possible.
#[must_use]
pub fn accept_state(state: &State) -> (String, bool) {
    let Some(fit) = state.fit_output() else {
        return ("Run the fit first.".to_owned(), false);
    };
    let plan = state.context.as_ref().and_then(|c| c.plan_id);
    let can = plan.is_some();
    let mut text = format!(
        "{}, residual rms {:.2} sigma",
        count_text(fit.fit.n_zones, "zone", "zones"),
        fit.fit.residual_rms
    );
    if let Some(l) = &fit.fit.lovo {
        let _ = write!(
            text,
            ", held-out views off by {:.1} dE (median), {:.1} dE (worst)",
            l.median_delta_e, l.max_delta_e
        );
    }
    text.push('.');
    if can {
        text.push_str(" Accept stores the color and the cached photos with the saved plan.");
    } else {
        text.push_str(" The plan is not saved yet: save it in the Rough Planner and this window updates at once. You can still export the report.");
    }
    (text, can)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::wizard::{
        fitwork::SurfaceChoice,
        test_fixtures::{
            Planner, context, image, one_view_rig, ready_state, shown_fit_state, wizard,
        },
        work::ViewFiles,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::Model as _;

    #[test]
    fn the_window_says_why_a_one_view_rig_cannot_be_used() {
        on_ui_thread(|| {
            let planner = Planner::default();
            let mut state = State::new();
            state.rigs = vec![one_view_rig()];
            state.rig_index = Some(0);
            state.context = Some(context(1, None));
            let host = wizard(&planner, state);
            push_rig(&host);
            assert_eq!(host.window.get_align_text().as_str(), TOO_FEW_VIEWS);

            let mut state = ready_state();
            state.rigs = vec![one_view_rig()];
            state.sync_views();
            state.files[0] = ViewFiles {
                stone: Some("stone.png".into()),
                white: vec!["white.png".into()],
                ..ViewFiles::default()
            };
            let host = wizard(&planner, state);
            host.window.invoke_prepare();
            assert_eq!(
                host.window.get_error_text().as_str(),
                "Load a stone photo and a white frame for at least two views first."
            );
            assert!(host.state.borrow().job.is_none());
        });
    }

    /// The mask legend has a "Holder" entry only when the view shows a holder
    /// (`PreparedView::holder_shown`, the rule of the mask note), and the other seven entries
    /// stay in both cases.
    #[test]
    fn the_mask_legend_lists_the_holder_only_with_a_holder() {
        let names = |holder: bool| -> Vec<String> {
            legend_rows(holder)
                .iter()
                .map(|row| row.name.to_string())
                .collect()
        };
        let without = names(false);
        let with = names(true);
        assert!(!without.iter().any(|name| name == "Holder"), "{without:?}");
        assert!(with.iter().any(|name| name == "Holder"), "{with:?}");
        assert_eq!(without.len() + 1, with.len());
        assert_eq!(without.len(), FLAG_COLOURS.len() - 1);
    }

    /// A cached view of 4 by 3 working pixels with no flag set.
    fn bare_view(name: &str) -> super::super::work::PreparedView {
        super::super::work::PreparedView::from_cache(0, name, image(4, 3))
    }

    /// `holder_shown` is true for a holder source or for holder pixels in the mask and false
    /// otherwise, and the mask note and the legend follow it: a view without a holder names no
    /// holder share and lists no Holder row; with either holder cause both do.
    #[test]
    fn the_holder_is_named_by_the_view_not_by_a_constant() {
        use pleochroma_cut_core::rough_plan::photometry::flag;
        let legend_has_holder = |view: &super::super::work::PreparedView| {
            legend_rows(view.holder_shown())
                .iter()
                .any(|row| row.name == "Holder")
        };

        let none = bare_view("Plain");
        assert!(!none.holder_shown());
        assert!(!none.mask_note().contains("holder"), "{}", none.mask_note());
        assert!(!legend_has_holder(&none));

        let mut sourced = bare_view("Sourced");
        sourced.holder_source = true;
        assert!(sourced.holder_shown());
        assert!(
            sourced.mask_note().contains(", holder 0 %"),
            "{}",
            sourced.mask_note()
        );
        assert!(legend_has_holder(&sourced));

        let mut pixels = bare_view("Pixels");
        let mut auto = pixels.masks.auto().clone();
        auto.set(1, 1, flag::HOLDER);
        auto.set(2, 1, flag::HOLDER);
        pixels.masks.set_auto(&pixels.observed.mask, auto);
        assert!(!pixels.holder_source, "no source, only pixels");
        assert!(pixels.holder_shown());
        // Two working pixels of the grid, printed as a whole percentage.
        let share = 2.0 * 100.0 / (pixels.grid.width * pixels.grid.height) as f64;
        let expected = format!(", holder {share:.0} %");
        assert!(
            pixels.mask_note().contains(&expected),
            "{}",
            pixels.mask_note()
        );
        assert!(legend_has_holder(&pixels));
    }

    #[test]
    fn accept_needs_a_fit_and_a_saved_plan() {
        assert_eq!(
            accept_state(&State::new()),
            ("Run the fit first.".to_owned(), false)
        );

        let mut state = shown_fit_state();
        state.context = Some(context(1, None));
        let (text, can) = accept_state(&state);
        assert!(!can);
        assert!(text.ends_with("You can still export the report."), "{text}");

        state.context = Some(context(1, Some(7)));
        let (text, can) = accept_state(&state);
        assert!(can);
        assert!(
            text.ends_with("Accept stores the color and the cached photos with the saved plan."),
            "{text}"
        );
        assert!(text.contains("held-out views"), "{text}");

        let shown = state.fit.as_mut().expect("a fit");
        std::sync::Arc::make_mut(&mut shown.output).fit.lovo = None;
        let (text, can) = accept_state(&state);
        assert!(can);
        assert!(!text.contains("held-out views"), "{text}");
    }

    /// The change's borrow has ended before the pushes read the state.
    #[test]
    fn a_change_ends_its_borrow_before_the_window_is_drawn() {
        on_ui_thread(|| {
            let host = wizard(&Planner::default(), shown_fit_state());
            push_all(&host);
            let before = host.window.get_windows_text();
            let got = change_inputs(&host, |state| {
                state.windows.insert(7);
                state.forget_fit();
                41
            });
            assert_eq!(got, 41);
            assert_ne!(host.window.get_windows_text(), before);
            assert_eq!(host.window.get_step_ok().row_data(6), Some(false));
            assert_eq!(host.window.get_fit_rows().row_count(), 0);
            assert!(host.state.try_borrow_mut().is_ok());
        });
    }

    #[test]
    fn the_surface_pills_follow_the_state() {
        on_ui_thread(|| {
            let host = wizard(&Planner::default(), State::new());
            for (surface, index) in [
                (SurfaceChoice::Polished, 0),
                (SurfaceChoice::Frosted(0.35), 1),
                (SurfaceChoice::FrostedAuto, 2),
                (SurfaceChoice::Polished, 0),
            ] {
                host.state.borrow_mut().surface = surface;
                push_surfaces(&host);
                assert_eq!(host.window.get_surface_index(), index, "{surface:?}");
            }
        });
    }

    #[test]
    fn rasters_become_images_of_the_same_size() {
        let image = to_image(&Rgba::filled(3, 2, [1, 2, 3, 255]));
        assert_eq!(image.size().width, 3);
        assert_eq!(image.size().height, 2);
        assert_eq!(to_image(&Rgba::filled(0, 0, [0; 4])).size().width, 0);
    }
}
