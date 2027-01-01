//! What Ray-Traced leaves out, as the page says it: from the live view and from a still of the
//! queue, and never for a delivery that is refused or for Path-Traced.

use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_web::{
    AppModel, RenderModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::{
    designs::{center_points_design, file_text, open},
    inclusions::{press, show_card},
    render_owner::{finish_export, start_export},
    still_queue::{FIRST_EDGE, Farm, add_job, downloaded, jobs, open_jobs},
};

const SILK: &str = "Ray-Traced leaves out inclusions and double refraction. Path-Traced shows them.";
/// The engine choice of the render panel.
const PATH: i32 = 0;
const RAY: i32 = 1;

/// The Ray-Traced sentences shown so far.
fn notices(page: &Page) -> Vec<String> {
    page.toasts()
        .into_iter()
        .map(|toast| toast.message)
        .filter(|message| message.starts_with("Ray-Traced leaves out"))
        .collect()
}

fn set_engine(page: &Page, engine: i32) {
    let render = page.ui().global::<RenderModel>();
    render.set_engine(engine);
    render.invoke_settings_edited();
    page.wait_ms(300);
}

fn open_in(page: &Page, material: &str) {
    let mut design = center_points_design(41.0);
    design.material.name = Some(material.to_owned());
    design.render_effects = StoneRenderEffects::default();
    open(page, &file_text(&design));
    page.wait_ms(300);
}

/// A Sapphire with Fine Silk, chosen on the Stone tab.
fn open_silky_sapphire(page: &Page) {
    open_in(page, "Sapphire");
    show_card(page);
    press(page, "Fine Silk");
}

/// The live view says the sentence once when Ray-Traced draws the silky stone, nothing for a
/// clear stone or under Path-Traced, and leaves an unrelated message standing. Fails when the
/// page's delivery target or its message callback drops the sentence, or says it under
/// Path-Traced.
#[test]
fn the_live_view_says_what_ray_traced_leaves_out() {
    Browser::new().page(|page| {
        open_silky_sapphire(page);
        assert_eq!(notices(page), [] as [String; 0], "Path-Traced");

        set_engine(page, RAY);
        assert_eq!(notices(page), [SILK]);

        open_in(page, "Spinel");
        assert_eq!(notices(page), [SILK], "a clear stone loses nothing");

        page.drop_file("bad.hdr", b"not a map".to_vec());
        page.settle();
        let warning = page.ui().global::<AppModel>().get_message();
        assert!(!warning.is_empty(), "the map is refused");
        set_engine(page, PATH);
        assert_eq!(page.ui().global::<AppModel>().get_message(), warning);

        open_silky_sapphire(page);
        assert_eq!(notices(page), [SILK], "Path-Traced shows the silk");
    });
}

/// A still of the queue says the sentence itself, with the live view paused behind another
/// tab. Fails when the still route no longer passes its scene's sentence to the page.
#[test]
fn a_still_of_the_queue_says_what_ray_traced_leaves_out() {
    Browser::new().page(|page| {
        open_silky_sapphire(page);
        let app = page.ui().global::<AppModel>();
        app.set_view_tab(1);
        app.invoke_view_tab_changed(1);
        page.settle();
        set_engine(page, RAY);
        add_job(page, FIRST_EDGE);
        assert_eq!(notices(page), [] as [String; 0], "nothing is drawn yet");

        open_jobs(page);
        jobs(page).invoke_start_queue();
        Farm::default().until(page, "the picture", downloaded(1));
        assert_eq!(notices(page), [SILK]);
    });
}

/// While an export holds the render Workers the live view delivers nothing and says nothing;
/// it says the sentence once it has them again. Fails when a refused delivery reports.
#[test]
fn a_delivery_that_is_refused_says_nothing() {
    Browser::new().page(|page| {
        open_silky_sapphire(page);
        let _ = start_export(page);
        set_engine(page, RAY);
        assert_eq!(notices(page), [] as [String; 0], "the export has the Workers");

        finish_export(page);
        page.wait_ms(300);
        assert_eq!(notices(page), [SILK]);
    });
}
