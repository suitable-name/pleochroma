//! The four pattern maps and the palette they are shown in.

use super::{
    super::{
        pattern_run::{land_pattern, map_images, show_maps},
        with_live_on,
    },
    *,
};
use crate::{CompareModel, gui::preferences::apply_high_contrast};
use pleochroma::color::metrics::PatternFigures;
use pleochroma_editor::compare_view::strip::{
    MAP_SIZE, MapPixels, PATTERN_RATED, PaletteMaps, PatternOutcome, RatedSide, SideMaps,
};
use slint::Image;

/// A whole opaque map of one gray.
fn gray_map(gray: u8) -> MapPixels {
    let cells = (MAP_SIZE * MAP_SIZE) as usize;
    MapPixels {
        rgba: [gray, gray, gray, 255].repeat(cells),
    }
}

fn gray_maps(static_gray: u8, reflection_gray: u8) -> SideMaps {
    SideMaps {
        static_map: gray_map(static_gray),
        reflection_map: gray_map(reflection_gray),
    }
}

/// Two sides whose eight maps have eight different grays.
fn rated_sides() -> [RatedSide; 2] {
    let side = |first: u8| RatedSide {
        figures: PatternFigures::default(),
        maps: PaletteMaps {
            standard: gray_maps(first, first + 10),
            high_contrast: gray_maps(first + 100, first + 110),
        },
    };
    [side(1), side(2)]
}

/// The first byte of each picture.
fn grays(images: &[Image]) -> Vec<u8> {
    images
        .iter()
        .map(|image| image.to_rgba8().expect("a picture").as_bytes()[0])
        .collect()
}

#[test]
fn the_four_pictures_come_from_the_palette_of_the_moment() {
    let mut sides = rated_sides();
    assert_eq!(grays(&map_images(&sides, false)), [1, 2, 11, 12]);
    assert_eq!(grays(&map_images(&sides, true)), [101, 102, 111, 112]);

    sides[0].maps.standard.static_map.rgba = vec![9, 9, 9];
    let [short, ..] = map_images(&sides, false);
    let pixels = short.to_rgba8().expect("a picture");
    assert_eq!((pixels.width(), pixels.height()), (MAP_SIZE, MAP_SIZE));
    assert!(pixels.as_bytes().iter().all(|byte| *byte == 0));
}

#[test]
fn a_high_contrast_switch_shows_the_other_maps_on_every_surface() {
    on_ui_thread(|| {
        release_all();
        apply_high_contrast(false);
        let b = bench(proposal(0));
        let pane = b.ui.global::<CompareModel>();
        let popped = b.window.global::<CompareModel>();
        // Without a session there is nothing to show.
        show_maps(Surface::Window);

        let origin = CompareOrigin::Optimize;
        show(Surface::Window, origin, KeepGuard::ViewOnly, job(1));
        let id = show(Surface::Embedded, origin, KeepGuard::ViewOnly, job(2));
        let begun = with_live_on(Surface::Embedded, |live| {
            let ready = live.ready.as_mut().expect("the session is solved");
            ready.metrics.begin_pattern(&ready.session).map(|request| request.run)
        });
        let run = begun.and_then(|(_, run)| run).expect("a rating");
        let rated = PatternOutcome::Rated(Box::new(rated_sides()));
        land_pattern(id, run, Ok(rated));

        let shown = || pane.get_pattern_before_static();
        assert_eq!(grays(&[shown()]), [1]);
        apply_high_contrast(true);
        assert_eq!(grays(&[shown()]), [101]);
        assert_eq!(pane.get_pattern_state(), PATTERN_RATED);
        apply_high_contrast(false);
        assert_eq!(grays(&[shown()]), [1]);
        for image in [
            popped.get_pattern_before_static(),
            popped.get_pattern_after_static(),
            popped.get_pattern_before_reflection(),
            popped.get_pattern_after_reflection(),
        ] {
            assert_eq!(image.size().width, 0);
        }
        release_all();
    });
}
