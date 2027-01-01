//! Optical Diagnostics over the Render view and in the export: what a refusal leaves, what the
//! hover names and the legend of the exported picture.

use std::path::Path;

use pleochroma_cut_core::design::{ConcaveTier, ConcaveTool, ToolMotion};
use pleochroma_web::{
    AppModel, OpticalModel, RenderModel,
    harness::{Browser, Download, Page},
};
use pleochroma_web_core::{host::native::workers::HeldReply, protocol::ToWorker};
use slint::ComponentHandle;

use crate::{
    designs::{center_points, center_points_design, file_text, open},
    pictures::{Tracer, picture_size},
};

/// Opens the Diagnostics panel and switches the overlay on, over a traced picture.
pub fn diagnose(page: &Page, tracer: &mut Tracer) {
    page.click_control("Diagnostics");
    page.click_control("Enable Optical Diagnostics");
    tracer.picture(page);
    assert!(
        page.ui().global::<OpticalModel>().get_ready(),
        "the map is up"
    );
}

/// Whether each of the two buttons of the switch can be pressed, what each says, and the line
/// at the bottom of the panel.
fn buttons(page: &Page) -> ([(bool, String); 2], String) {
    let read = |label: &str| (page.is_enabled(label), page.description_of(label));
    let limitations = page.ui().global::<OpticalModel>().get_limitations();
    (
        [read("Refresh Diagnostic Map"), read("Look at This Design")],
        limitations.to_string(),
    )
}

/// Fails when a button that does nothing can be pressed, a button does not say why it is off,
/// or the line of the last pass stays after the diagnostics are switched off.
#[test]
fn switched_off_diagnostics_offer_nothing_to_press() {
    const OFF: &str = "Switch on Enable Optical Diagnostics first.";
    let assert_off = |page: &Page| {
        let ([refresh, look], limitations) = buttons(page);
        for (enabled, said) in [refresh, look] {
            assert!(!enabled);
            assert_eq!(said, OFF);
        }
        assert_eq!(limitations, "");
    };
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        page.click_control("Diagnostics");
        assert_off(page);

        page.click_control("Enable Optical Diagnostics");
        tracer.picture(page);
        let ([refresh, look], limitations) = buttons(page);
        assert!(refresh.0 && look.0);
        assert!(
            limitations.starts_with("Branches below one thousandth stop."),
            "{limitations}"
        );

        // Another tab suspends the overlay: its line stays.
        page.click("Solid");
        assert_eq!(
            page.ui().global::<OpticalModel>().get_limitations(),
            limitations.as_str()
        );
        page.click("Render");
        tracer.picture(page);

        // Off again: as at first.
        page.click_control("Enable Optical Diagnostics");
        assert_off(page);

        // While the look is out, the button says so. An answered look puts the two layer
        // boxes in the button's place, so this comes last.
        page.click_control("Enable Optical Diagnostics");
        tracer.picture(page);
        page.click_control("Look at This Design");
        assert!(!page.is_enabled("Looking..."));
        assert_eq!(
            page.description_of("Looking..."),
            "The design is being looked at."
        );
    });
}

/// Draws the rock layer "Static When Rocked" too.
fn look(page: &Page, tracer: &mut Tracer) {
    page.ui().global::<OpticalModel>().invoke_look_at_design();
    page.settle();
    tracer.picture(page);
    let model = page.ui().global::<OpticalModel>();
    assert!(model.get_pattern_sensed());
    model.set_static_when_rocked(true);
    model.invoke_changed_style();
    tracer.picture(page);
    assert!(page.ui().global::<OpticalModel>().get_pattern_ready());
}

fn assert_nothing_shown(page: &Page, when: &str) {
    let model = page.ui().global::<OpticalModel>();
    assert!(!model.get_ready(), "{when}: the map");
    assert!(!model.get_pattern_ready(), "{when}: the rock layer");
    assert_eq!(model.get_summary(), "", "{when}: the shares");
    assert_eq!(model.get_hover_text(), "", "{when}: the read-out");
}

/// The panel says Unavailable and names every word of `reason`.
fn assert_reason(page: &Page, reason: &[&str], when: &str) {
    let model = page.ui().global::<OpticalModel>();
    assert_eq!(model.get_status_text(), "Unavailable", "{when}: the status");
    let limitations = model.get_limitations();
    for word in reason {
        assert!(limitations.contains(word), "{when}: {limitations}");
    }
}

/// Has a Worker compute the diagnostic tile it was asked for and keeps the reply back.
fn hold_tile(page: &Page) -> HeldReply {
    let workers = page.workers();
    let is_tile = |message: &ToWorker| matches!(message, ToWorker::OpticalTile { .. });
    for worker in workers.alive() {
        loop {
            let inbox = workers.inbox(worker.id);
            if !inbox.iter().any(is_tile) {
                break;
            }
            let next = inbox.first().is_some_and(is_tile);
            let reply = workers.compute_next(worker.id);
            if next {
                return reply.expect("the tile is computed");
            }
            if let Some(reply) = reply {
                workers.deliver(reply);
            }
        }
    }
    panic!("no diagnostic tile waits in a Worker");
}

/// An empty design and an unknown material hide
/// both layers, the shares and the read-out and say why; late replies change nothing; the
/// layers return with a picture of a valid design. Fails when a refusal clears only the map
/// (the rock layer and the shares stay up), gives the other reason or is taken back by a late
/// reply.
#[test]
fn a_refusal_clears_both_layers_and_the_readouts() {
    let empty = {
        let mut design = center_points_design(41.0);
        design.tiers.clear();
        design.tier_ids.clear();
        design.tier_targets.clear();
        file_text(&design)
    };
    let blocked = {
        let mut design = center_points_design(41.0);
        design.material.name = Some("Unobtainium".to_owned());
        file_text(&design)
    };
    let cases: [(&str, String, &[&str]); 2] = [
        ("no planes", empty, &["No solved geometry"]),
        (
            "a blocked material",
            blocked,
            &["Unobtainium", "not in the library"],
        ),
    ];
    for (what, refused, reason) in cases {
        Browser::new().page(|page| {
            let mut tracer = Tracer::default();
            open(page, &center_points(41.0));
            diagnose(page, &mut tracer);
            look(page, &mut tracer);
            assert_ne!(
                page.ui().global::<OpticalModel>().get_summary(),
                "",
                "{what}"
            );

            page.ui().global::<OpticalModel>().invoke_refresh();
            page.settle();
            let late = hold_tile(page);
            open(page, &refused);
            page.wait_ms(500);
            assert_nothing_shown(page, what);
            assert_reason(page, reason, what);
            page.workers().deliver(late);
            page.wait_ms(100);
            assert_nothing_shown(page, "after the held reply");
            assert_reason(page, reason, "after the held reply");
            tracer.picture(page);
            assert_nothing_shown(page, "after the late replies");
            assert_reason(page, reason, "after the late replies");

            open(page, &center_points(41.0));
            tracer.picture(page);
            let model = page.ui().global::<OpticalModel>();
            assert!(model.get_ready(), "{what}: the map returns");
            for word in reason {
                assert!(!model.get_limitations().contains(word), "{what}: recovered");
            }
            assert!(model.get_pattern_ready(), "{what}: the rock layer returns");
        });
    }
}

/// The read-out at the middle of the picture
/// names the table tier, is gone outside the picture and does not survive a new geometry.
/// Fails when the hover passes no labels (it reads "Facet N (Tier Label Unavailable)").
#[test]
fn the_hover_names_the_facet_under_the_pointer() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        // Nearly straight down onto the table.
        let distance = page.app().view.distance;
        let model = page.ui().global::<AppModel>();
        model.set_yaw(0.0);
        model.set_pitch(1.48);
        model.invoke_camera_changed(0.0, 1.48, distance);
        page.settle();
        diagnose(page, &mut tracer);
        // The panel closes, so the pointer reaches the picture.
        page.click_control("Diagnostics");
        let (x, y, width, height) = page.rect_of_id("MainArea::render-view");
        let middle = (width.mul_add(0.5, x), height.mul_add(0.5, y));
        page.pointer_move(middle.0, middle.1);
        let text = page
            .ui()
            .global::<OpticalModel>()
            .get_hover_text()
            .to_string();
        assert!(text.contains("| T ("), "{text}");
        assert!(
            text.contains("Reflections") && text.contains("Exit"),
            "{text}"
        );

        page.pointer_move(2.0, 2.0);
        assert_eq!(page.ui().global::<OpticalModel>().get_hover_text(), "");

        page.pointer_move(middle.0, middle.1);
        assert_ne!(page.ui().global::<OpticalModel>().get_hover_text(), "");
        open(page, &center_points(43.0));
        page.wait_ms(100);
        assert_eq!(page.ui().global::<OpticalModel>().get_hover_text(), "");
    });
}

/// The center-point design with an unnamed table and a ball cut into a crown corner.
pub fn carved_with_an_unnamed_table() -> String {
    let mut design = center_points_design(41.0);
    design.tiers[4].name = String::new();
    design.concave_tiers.push(ConcaveTier {
        name: "Dimple".to_owned(),
        angle_deg: 45.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Sphere,
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.6,
        tool_angle_deg: None,
        motion: ToolMotion::Plunge,
    });
    design.ensure_concave_tier_ids();
    file_text(&design)
}

/// The first read-out containing `wanted` as the pointer sweeps the Render view.
fn read_out_with(page: &Page, wanted: &str) -> String {
    let (x, y, width, height) = page.rect_of_id("MainArea::render-view");
    for row in 1..40_u8 {
        for column in 1..40_u8 {
            page.pointer_move(
                width.mul_add(f32::from(column) / 40.0, x),
                height.mul_add(f32::from(row) / 40.0, y),
            );
            let text = page
                .ui()
                .global::<OpticalModel>()
                .get_hover_text()
                .to_string();
            if text.contains(wanted) {
                return text;
            }
        }
    }
    panic!("no read-out contains {wanted:?}");
}

/// In a letterboxed view the read-out names a concave tool by its
/// ordinal, with the exit and the reflection count, and an unnamed table by its cutting code.
/// Fails when the hover passes no plane count (the tool reads as a facet).
#[test]
fn the_hover_names_a_concave_tool_and_an_unnamed_plane() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &carved_with_an_unnamed_table());
        diagnose(page, &mut tracer);
        page.click_control("Diagnostics");
        // A window narrower than tall: the raster keeps its least aspect and is letterboxed.
        page.resize(600, 1100);
        tracer.picture(page);
        let (view_width, view_height) = page.app().render_view_size;
        let (width, height) = picture_size(page);
        assert!(
            view_width / view_height + 0.01 < width as f32 / height as f32,
            "letterboxed: {view_width} x {view_height} shows {width} x {height}"
        );

        let tool = read_out_with(page, "| Concave Tool Surface 1 (Tier Label Unavailable) (");
        assert!(tool.contains("| Exit "), "{tool}");
        let reflections = tool
            .split(" Reflections")
            .next()
            .and_then(|before| before.rsplit(' ').next())
            .expect("a count");
        assert!(reflections.parse::<u32>().is_ok(), "{tool}");
        // Every tier has a cutting code, so the unnamed table reads by it; the fallback is
        // left for planes of no tier.
        let table = read_out_with(page, "| T (");
        assert!(!table.contains("(Tier Label Unavailable)"), "{table}");
    });
}

/// Exports a picture of `long_edge` pixels with the diagnostics included or not; returns the
/// downloads.
fn export(
    page: &Page,
    tracer: &mut Tracer,
    long_edge: i32,
    with_diagnostics: bool,
) -> Vec<Download> {
    let before = page.downloads().len();
    page.ui().global::<AppModel>().invoke_export_png();
    page.settle();
    let render = page.ui().global::<RenderModel>();
    render.set_export_long_edge(long_edge);
    render.set_export_spp(16);
    render.set_export_denoise(false);
    render.set_export_color_space(0);
    render.invoke_export_edited();
    page.settle();
    if with_diagnostics {
        page.click_control("Include Optical Diagnostics (4 Samples/Pixel)");
    }
    page.click_control("Export");
    for _ in 0..40 {
        tracer.picture(page);
        if page.downloads().len() > before {
            break;
        }
    }
    page.downloads().split_off(before)
}

fn pixels(download: &Download) -> (u32, u32, Vec<u8>) {
    let image = image::load_from_memory(&download.bytes)
        .expect("a PNG")
        .into_rgba8();
    (image.width(), image.height(), image.into_raw())
}

const fn at(width: u32, pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = (y * width + x) as usize * 4;
    [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

/// The picture and, with diagnostics, the companion text of an export.
fn png(files: &[Download]) -> &Download {
    files
        .iter()
        .find(|file| {
            Path::new(&file.name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
        })
        .expect("a picture")
}

fn companion(files: &[Download]) -> String {
    let file = files
        .iter()
        .find(|file| file.name.ends_with(".optical.txt"))
        .expect("a companion text");
    String::from_utf8(file.bytes.clone()).expect("text")
}

fn choose_layers(page: &Page, windowing: bool, extinction: bool, brilliance: bool) {
    let model = page.ui().global::<OpticalModel>();
    model.set_windowing(windowing);
    model.set_extinction(extinction);
    model.set_brilliance(brilliance);
    model.set_fire(false);
    model.set_scintillation(false);
    model.set_map_mode(false);
    model.invoke_changed_style();
    page.settle();
}

/// An export with windowing and brilliance has
/// their two swatches in the bottom left corner and names the same layers in its text; with
/// extinction instead both follow; an unchecked export is pixel for pixel the one made before
/// Diagnostics was ever switched on. Fails when the legend is not drawn after the bands.
#[test]
fn a_diagnostic_export_carries_the_legend() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        tracer.picture(page);
        assert_ne!(picture_size(page), (0, 0));
        let untouched = export(page, &mut tracer, 320, false);
        assert_eq!(untouched.len(), 1, "no companion file");
        diagnose(page, &mut tracer);
        choose_layers(page, true, false, true);

        let marked = export(page, &mut tracer, 320, true);
        assert_eq!(marked.len(), 2, "the picture and its text");
        let text = companion(&marked);
        assert!(
            text.contains(
                "Layers [windowing, extinction, brilliance, Fire]: [true, false, true, false]"
            ),
            "{text}"
        );
        let (width, height, marked) = pixels(png(&marked));
        // A panel of a title and two rows of 15 pixels with 5 of padding, 5 above the bottom.
        let top = height - 60;
        assert_eq!(at(width, &marked, 15, top + 27), [0, 166, 255, 255]);
        assert_eq!(at(width, &marked, 15, top + 42), [51, 217, 115, 255]);
        assert_eq!(at(width, &marked, 6, top + 1), [24, 24, 28, 255]);

        choose_layers(page, false, true, false);
        // The check box keeps its state, so this export is marked too.
        let other = export(page, &mut tracer, 320, false);
        let text = companion(&other);
        assert!(
            text.contains(
                "Layers [windowing, extinction, brilliance, Fire]: [false, true, false, false]"
            ),
            "{text}"
        );
        let (width, height, other) = pixels(png(&other));
        assert_eq!(at(width, &other, 15, height - 45 + 27), [217, 77, 191, 255]);

        page.ui().global::<OpticalModel>().set_include_still(false);
        let plain = export(page, &mut tracer, 320, false);
        assert_eq!(plain.len(), 1, "no companion file");
        assert!(
            pixels(png(&plain)) == pixels(png(&untouched)),
            "the unchecked export is the plain picture"
        );
    });
}

/// A picture that cannot hold the whole legend is refused with the reason, while a plain one
/// of the same size is exported; a larger size then gives picture and text.
///
/// Fails when the legend is cut to the picture and the export reports success.
#[test]
fn a_diagnostic_export_too_small_for_its_legend_is_refused() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        tracer.picture(page);
        let plain = export(page, &mut tracer, 5, false);
        assert_eq!(plain.len(), 1);
        let (width, height, _) = pixels(&plain[0]);
        assert_eq!(width.max(height), 5);

        diagnose(page, &mut tracer);
        choose_layers(page, true, false, true);
        let refused = export(page, &mut tracer, 5, true);
        assert_eq!(refused.len(), 0);
        let render = page.ui().global::<RenderModel>();
        let status = render.get_export_status();
        assert!(
            status.starts_with("Cannot export: ") && status.contains("too small"),
            "{status}"
        );
        assert!(render.get_export_open());

        // The check box keeps its state, so the corrected size is marked too.
        let corrected = export(page, &mut tracer, 320, false);
        assert_eq!(corrected.len(), 2);
    });
}

/// A picture too large for one diagnostic band carries the layers
/// in both bands and the legend once. Fails when a band is not composed, or the legend is
/// drawn before the last band replaces its rows.
#[test]
fn a_diagnostic_export_of_several_bands_carries_the_legend() {
    /// The pixel limit of one band (`MAX_DIAGNOSTIC_PIXELS`).
    const BAND_PIXELS: u32 = 1 << 20;
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        tracer.picture(page);
        let plain = export(page, &mut tracer, 1536, false);
        diagnose(page, &mut tracer);
        choose_layers(page, true, false, true);
        let marked = export(page, &mut tracer, 1536, true);

        let (width, height, marked) = pixels(png(&marked));
        assert!(
            width * height > BAND_PIXELS,
            "{width} x {height} is one band"
        );
        let (_, _, plain) = pixels(png(&plain));
        let second_band = BAND_PIXELS / width;
        let differs = |rows: std::ops::Range<u32>| {
            rows.flat_map(|y| (width / 3..width).map(move |x| (x, y)))
                .any(|(x, y)| at(width, &marked, x, y) != at(width, &plain, x, y))
        };
        assert!(differs(0..second_band), "the first band has its layers");
        assert!(
            differs(second_band..height),
            "the second band has its layers"
        );
        // The legend's text size is a fortieth of the shorter side.
        let em = (width.min(height) / 40).clamp(10, 64);
        let (padding, row) = (em / 2, em * 3 / 2);
        let top = height - (3 * row + 2 * padding) - padding;
        let swatch = (
            2 * padding + em / 2,
            top + padding + row + (row - em) / 2 + em / 2,
        );
        assert_eq!(at(width, &marked, swatch.0, swatch.1), [0, 166, 255, 255]);
    });
}
