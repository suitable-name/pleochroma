//! The sample counts and anti-aliasing pills of the Edit Render Job dialog.

use pleochroma::renderer::engine::AA_TAP_CHOICES;
use pleochroma_cut_test_support::app_source::parts;
use pleochroma_cut_ui_units::{
    AccessibleRole, JobEditDialogUnit, JobEditModel, click, exists, find, on_ui_thread, pump,
};
use pleochroma_rules::SlintTree;
use slint::ComponentHandle as _;

#[test]
fn the_samples_slider_speaks_the_count() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        let value = || find(&ui, AccessibleRole::Slider, "Samples per Pixel").accessible_value();
        job.set_sample_exponent(10);
        pump(0);
        assert_eq!(value().as_deref(), Some("1024 samples per pixel"));
        job.set_samples_from_job(true);
        job.set_job_samples(100);
        pump(0);
        assert_eq!(value().as_deref(), Some("100 samples per pixel"));
    });
    let hint = parts("ui/components/render_jobs/job_edit_dialog.slint")
        .iter()
        .find_map(|part| {
            let tree = SlintTree::new(part);
            tree.blocks()
                .iter()
                .enumerate()
                .filter(|(_, block)| block.kind == "ValueSlider")
                .flat_map(|(id, _)| tree.bindings(id))
                .find(|binding| binding.name == "hint")
                .map(|binding| binding.value.trim_matches('"').to_owned())
        });
    assert!(hint.is_some_and(|hint| !hint.is_empty()));
}

#[test]
fn the_sample_line_shows_what_rust_sends() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        job.set_is_ray(true);
        job.set_ray_taps_index(1);
        job.set_ray_samples(77);
        pump(0);
        assert!(exists(&ui, "77"));
    });
}

#[test]
fn the_anti_aliasing_pills_of_a_job_explain_themselves() {
    on_ui_thread(|| {
        let ui = JobEditDialogUnit::new().expect("the unit is built");
        let job = ui.global::<JobEditModel>();
        job.set_open(true);
        job.set_is_ray(true);
        pump(0);
        let labels: Vec<String> = AA_TAP_CHOICES
            .iter()
            .map(|&taps| {
                if taps == 1 {
                    "Off".to_string()
                } else {
                    format!("{taps}\u{d7}")
                }
            })
            .collect();
        for (index, label) in (0_i32..).zip(&labels) {
            click(&find(&ui, AccessibleRole::RadioButton, label));
            pump(600);
            assert_eq!(job.get_ray_taps_index(), index, "{label}");
        }
        let said =
            |label: &str| find(&ui, AccessibleRole::RadioButton, label).accessible_description();
        let off = "One ray per pixel, no smoothing of edges.";
        assert_eq!(said("Off").as_deref(), Some(off));
        for rays in [4, 8, 16] {
            let sentence = format!(
                "{rays} rays at fixed places in every pixel. \
                 More rays give smoother edges and take longer."
            );
            let pill = said(&format!("{rays}\u{d7}"));
            assert_eq!(pill.as_deref(), Some(sentence.as_str()), "{rays}");
        }
        assert!(exists(&ui, "Samples per Pixel (set by Anti-Aliasing):"));
    });
}
