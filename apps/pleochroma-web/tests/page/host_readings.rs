//! The shared host sequence on the read-out of the Render tab.
//!
//! Each result answers a request the page made after a real change: the head slider, then
//! the Material list and the slider for the recovery, then a dropped map.

use pleochroma::optics::raytracer::LightingPreset;
use pleochroma_cut_core::MaterialSelection;
use pleochroma_editor::host_readings::{
    DESIGN_MATERIAL, HOST_READINGS, HostReading, OTHER_MATERIAL,
};
use pleochroma_web::{
    MetricsModel, StoneModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::solve::{ScoredUnder, host_readings::host_result};
use slint::{ComponentHandle, Model};

use crate::{
    design_lighting::map,
    designs::{center_points_design, file_text},
    popover_values::{HudJob, answer_view, card_figures, drive, set_head, start_with},
    stone_tab::show_stone_tab,
};

/// What the read-out says of one answer, written by hand.
struct Said {
    /// Labels and spoken values that must be there.
    shown: &'static [&'static str],
    /// Labels that must not be there: placeholders and numbers of an earlier result.
    gone: &'static [&'static str],
    caption: &'static str,
}

const SAID: [Said; 5] = [
    Said {
        shown: &[
            "0%",
            "1.5%",
            "40%",
            "Windowing: 5%",
            "Extinction: 29%",
            "27",
            "Zones (ASET-style)",
        ],
        gone: &["Fire: not measured", "Scintillation: not measured"],
        caption: "Under Light Tent, head shadow 16\u{b0}",
    },
    Said {
        shown: &[
            "0%",
            "Fire: not measured",
            "Scintillation: not measured",
            "Windowing: 5%",
            "Extinction: 29%",
        ],
        gone: &["8.5%", "77%", "1.5%", "40%"],
        caption: "Under Light Tent, head shadow 17\u{b0}",
    },
    Said {
        shown: &["No light in this view to measure."],
        gone: &[
            "Brilliance:",
            "0%",
            "88%",
            "Windowing: 5%",
            "Windowing: 11%",
            "Fire: not measured",
            "Zones (ASET-style)",
        ],
        caption: "",
    },
    Said {
        shown: &["Metrics unavailable: there is no usable stone to measure"],
        gone: &[
            "Brilliance:",
            "88%",
            "Windowing: 11%",
            "Zones (ASET-style)",
            "No light in this view to measure.",
        ],
        caption: "",
    },
    Said {
        shown: &[
            "62%",
            "2.5%",
            "35%",
            "Windowing: 6%",
            "Extinction: 18%",
            "41",
            "Zones (ASET-style)",
        ],
        gone: &[
            "0%",
            "Fire: not measured",
            "Metrics unavailable: there is no usable stone to measure",
        ],
        caption: "Under Light Tent, head shadow 22\u{b0}",
    },
];

fn check(page: &Page, said: &Said) {
    for label in said.shown {
        assert!(page.has(label), "{}: {label}", said.caption);
    }
    for label in said.gone {
        assert!(!page.has(label), "{}: {label}", said.caption);
    }
    let caption = page.ui().global::<MetricsModel>().get_scored_under_text();
    assert_eq!(caption, said.caption);
}

/// The answer to `reading` under Light Tent, as the Worker would send it for `job`.
fn answer(page: &Page, job: &HudJob, reading: &HostReading) {
    let tent = ScoredUnder::Preset(LightingPreset::LightTent.index());
    answer_view(page, job, host_result(reading, tent));
}

/// Picks `name` in the Material list, through the list's own callback.
fn pick_material(page: &Page, name: &str) {
    show_stone_tab(page);
    let stone = page.ui().global::<StoneModel>();
    let row = stone
        .get_material_options()
        .iter()
        .position(|option| option.as_str() == name)
        .expect("the material is listed");
    stone.invoke_material_picked(i32::try_from(row).expect("a short list"));
}

/// The next request, which must carry the head and material of `reading`.
fn request(page: &Page, reading: &HostReading) -> HudJob {
    let job = drive(page, &card_figures()).expect("the change is measured");
    assert_eq!(job.2.head_shadow_deg.to_bits(), reading.head_deg.to_bits());
    assert_eq!(job.2.material.name, reading.material);
    job
}

/// Fails when the read-out shows a measured zero as missing, a placeholder of an
/// absent figure as a number (without the guard of `metrics::hud::finish`), keeps the
/// caption or numbers of an earlier result, or takes the first request's answer for a later
/// one (without the job check of `SolveClient`'s `on_message`).
#[test]
fn host_readings_keep_zero_absence_and_identity() {
    Browser::new().page(|page| {
        let mut design = center_points_design(41.0);
        design.material = MaterialSelection {
            name: Some(DESIGN_MATERIAL.to_owned()),
            ..MaterialSelection::default()
        };
        let first = start_with(page, &card_figures(), &file_text(&design));
        assert_eq!(first.2.material.name, DESIGN_MATERIAL);
        assert_eq!(first.2.head_shadow_deg.to_bits(), 16.0_f32.to_bits());

        let mut executed = Vec::new();
        for (reading, said) in HOST_READINGS.iter().zip(&SAID) {
            // The first request is the one `start_with` left waiting.
            let job = if executed.is_empty() {
                first.clone()
            } else {
                if reading.material == OTHER_MATERIAL {
                    pick_material(page, OTHER_MATERIAL);
                }
                set_head(page, reading.head_deg);
                request(page, reading)
            };
            answer(page, &job, reading);
            check(page, said);
            executed.push(reading.request);
        }
        assert_eq!(executed, [11, 12, 13, 14, 15]);

        // A newer request waits, for a view under a dropped map. The first request's answer
        // arrives again: nothing changes.
        page.drop_file("studio.hdr", map(1));
        let waiting = drive(page, &card_figures()).expect("the map's view is measured");
        assert!(waiting.2.hdr_id.is_some());
        assert_eq!(waiting.0, first.0, "the same Worker answers both");
        answer(page, &first, &HOST_READINGS[0]);
        check(page, &SAID[4]);

        // Its own answer was scored under the preset: the map was not loaded.
        answer(page, &waiting, &HOST_READINGS[4]);
        check(
            page,
            &Said {
                caption: "Under Light Tent, head shadow 22\u{b0}, map not loaded",
                ..SAID[4]
            },
        );
    });
}
