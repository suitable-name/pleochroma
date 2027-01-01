use super::super::export::{
    CompanionScene, ExportScene, companion_text, compose_tile_rows, error_text, refusal,
    sweep_legend, to_display_space,
};
use pleochroma::{
    color::{
        ColorSpace,
        metrics::{OpticalImage, OpticalImageError, OpticalPixel},
    },
    optics::raytracer::LightingPreset,
    renderer::optical_overlay::OpticalPresentation,
};

fn refusal_scene(style: Option<OpticalPresentation>) -> ExportScene {
    ExportScene {
        optical_diagnostics: style,
        lighting_preset: LightingPreset::LightTent,
        has_hdr: false,
        has_planes: true,
        stone_posed: false,
    }
}

fn companion_scene(style: Option<OpticalPresentation>) -> CompanionScene<'static> {
    CompanionScene {
        optical_diagnostics: style,
        material_name: "Diamond",
        lighting_preset: LightingPreset::LightTent,
        has_hdr: false,
        head_shadow_deg: 16.0,
        distance: 2.4,
        frosted: false,
        energy_computed: true,
    }
}

#[test]
fn refusals_name_aset_empty_stones_and_empty_layer_choices() {
    let mut scene = refusal_scene(None);
    assert_eq!(refusal(&scene), None, "no opt-in, nothing to refuse");
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    assert_eq!(refusal(&scene), None);
    let style = scene.optical_diagnostics.as_mut().unwrap();
    style.layers = [false; 4];
    assert!(refusal(&scene).unwrap().contains("layer"));
    scene.optical_diagnostics.as_mut().unwrap().map_mode = true;
    assert_eq!(refusal(&scene), None, "the map alone is a valid choice");
    scene.lighting_preset = LightingPreset::Aset;
    assert!(refusal(&scene).unwrap().contains("ASET"));
    scene.has_hdr = true;
    assert_eq!(refusal(&scene), None, "an HDR map replaces the preset");
    scene.has_hdr = false;
    scene.lighting_preset = LightingPreset::LightTent;
    scene.has_planes = false;
    assert!(refusal(&scene).unwrap().contains("facets"));
    scene.has_planes = true;
    scene.optical_diagnostics = None;
    assert_eq!(refusal(&scene), None);
}

#[test]
fn a_stone_pose_refuses_an_export_with_diagnostics_only() {
    let mut scene = refusal_scene(None);
    scene.stone_posed = true;
    assert_eq!(refusal(&scene), None, "no opt-in, nothing to refuse");
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    assert!(refusal(&scene).unwrap().contains("Stone Pose"));
    scene.stone_posed = false;
    assert_eq!(refusal(&scene), None);
}

#[test]
fn scintillation_alone_is_a_valid_layer_choice_and_the_legend_names_it() {
    let style = OpticalPresentation {
        layers: [false; 4],
        scintillation: true,
        ..OpticalPresentation::default()
    };
    assert_eq!(refusal(&refusal_scene(Some(style))), None);
    let mut scene = companion_scene(Some(style));
    let with = sweep_legend(&scene, 8, 8, "Sweep").unwrap();
    assert!(
        with.contains(
            "Scintillation (white-violet diamonds): how much each spot changes over a rock of +/-3 degrees in two directions, fixed scale 0-100.\n"
        ),
        "{with}"
    );
    assert!(
        with.contains(
            "Analytical light paths; Fire = dispersion potential, color spread of 420 to 620 nm on a fixed scale from 0.38 to 1.22 degrees.\n"
        ),
        "{with}"
    );
    assert!(!with.contains("HUD"), "{with}");
    // Without the layer the legend has no scintillation line.
    scene.optical_diagnostics = Some(OpticalPresentation {
        layers: [false; 4],
        map_mode: true,
        ..OpticalPresentation::default()
    });
    let without = sweep_legend(&scene, 8, 8, "Sweep").unwrap();
    assert!(!without.contains("Scintillation"), "{without}");
    assert!(
        without.ends_with("Light left untraced is Unresolved.\nSweep\n"),
        "{without}"
    );
    assert_eq!(sweep_legend(&companion_scene(None), 8, 8, "Sweep"), None);
}

#[test]
fn the_video_legend_has_no_pose_and_changes_with_every_setting() {
    let mut scene = companion_scene(None);
    assert_eq!(sweep_legend(&scene, 8, 8, "Sweep"), None);
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    let base = sweep_legend(&scene, 8, 8, "Sweep axis 0").unwrap();
    assert!(base.contains("Pose varies per frame"));
    assert!(base.ends_with("Sweep axis 0\n"));
    for changed in [
        OpticalPresentation {
            opacity: 0.8,
            ..OpticalPresentation::default()
        },
        OpticalPresentation {
            layers: [true, true, false, false],
            ..OpticalPresentation::default()
        },
        OpticalPresentation {
            map_mode: true,
            ..OpticalPresentation::default()
        },
        OpticalPresentation {
            high_contrast: true,
            ..OpticalPresentation::default()
        },
    ] {
        scene.optical_diagnostics = Some(changed);
        assert_ne!(sweep_legend(&scene, 8, 8, "Sweep axis 0").unwrap(), base);
    }
}

#[test]
fn the_companion_text_records_the_settings_and_says_when_a_stone_is_frosted() {
    let style = OpticalPresentation {
        layers: [true; 4],
        opacity: 0.8,
        ..OpticalPresentation::default()
    };
    let mut scene = companion_scene(Some(style));
    let text = companion_text(&scene, Some([0.5, 0.25]), 64, 40, style);
    assert!(text.contains("Optical diagnostics model 2"), "{text}");
    assert!(
        text.contains("Sampling: 64 x 40, 4 deterministic samples/pixel"),
        "{text}"
    );
    assert!(
        text.contains("Pose yaw 0.5000000, pitch 0.2500000 radians; distance 2.40000."),
        "{text}"
    );
    assert!(text.contains("Material: Diamond"), "{text}");
    assert!(text.contains("head-shadow 16.000 degrees."), "{text}");
    assert!(
        text.contains("scattering, frosting and edge rounding are not reproduced.\n"),
        "{text}"
    );
    assert!(!text.contains("Frosted facets"), "{text}");
    assert!(!text.contains("Scintillation"), "{text}");
    assert!(!text.contains("HDR replaces preset"), "{text}");

    scene.frosted = true;
    let text = companion_text(&scene, Some([0.5, 0.25]), 64, 40, style);
    assert!(!text.contains("frosting,"), "{text}");
    assert!(
        text.contains(
            "Frosted facets and the frosted girdle are traced as drawn; Ground surface grades are not."
        ),
        "{text}"
    );
    assert!(
        text.contains("scattering and edge rounding are not reproduced."),
        "{text}"
    );

    scene.has_hdr = true;
    let text = companion_text(&scene, Some([0.5, 0.25]), 64, 40, style);
    assert!(text.contains(" (HDR replaces preset)"), "{text}");
}

/// The legend states model 2. Fails when it names another stop rule than the branch
/// cutoff, hides that a limit can stop a path earlier or that untraced light is Unresolved,
/// lists birefringence or surface glare as not reproduced, or loses the frost words.
#[test]
fn the_companion_text_states_model_two() {
    const STOP: &str = "Branches below one thousandth stop. Limits or an unsolved crossing can \
                        stop a path earlier. Light left untraced is Unresolved.\n";
    let style = OpticalPresentation {
        layers: [true; 4],
        ..OpticalPresentation::default()
    };
    let mut scene = companion_scene(Some(style));
    for (frosted, estimate) in [
        (
            false,
            "Geometric estimate: body absorption, color zoning, scattering, frosting and edge \
             rounding are not reproduced.\n",
        ),
        (
            true,
            "Geometric estimate: body absorption, color zoning, scattering and edge rounding \
             are not reproduced. Frosted facets and the frosted girdle are traced as drawn; \
             Ground surface grades are not.\n",
        ),
    ] {
        scene.frosted = frosted;
        let text = companion_text(&scene, None, 8, 8, style);
        assert!(
            text.contains("Sampling: 8 x 8, 4 deterministic samples/pixel; finished geometry.\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "The classes are shares of the samples; the shade of the Brilliance layer is \
                 energy; Fire is independent. Unknown observations are retained.\n"
            ),
            "{text}"
        );
        assert!(text.ends_with(&format!("{estimate}{STOP}")), "{text}");
        for gone in [
            concat!("ten-", "bounce"),
            concat!("hit rays, ", "not radiance"),
            "Bounce-budget",
            "polarization",
            "birefringence",
            "surface glare",
            concat!("own ", "emission"),
        ] {
            assert!(!text.contains(gone), "{gone:?} in {text}");
        }
    }
}

/// The companion text of a picture whose maps came without energies says that the
/// Brilliance layer is missing.
///
/// Fails when the text lists the layer and says nothing.
#[test]
fn the_companion_text_says_when_the_energies_are_missing() {
    let style = OpticalPresentation {
        layers: [true; 4],
        ..OpticalPresentation::default()
    };
    let mut scene = companion_scene(Some(style));
    let line = "The Brilliance layer is not drawn";
    assert!(!companion_text(&scene, None, 8, 8, style).contains(line));
    scene.energy_computed = false;
    assert!(companion_text(&scene, None, 8, 8, style).contains(line));
    let without = OpticalPresentation {
        layers: [true, false, false, false],
        ..style
    };
    assert!(!companion_text(&scene, None, 8, 8, without).contains(line));
}

#[test]
fn error_text_names_every_failure_in_plain_words() {
    assert_eq!(
        error_text(OpticalImageError::EmptyGeometry),
        "the stone has no geometry to analyze"
    );
    assert_eq!(
        error_text(OpticalImageError::InvalidInput),
        "the scene is not valid for the analysis"
    );
    assert_eq!(
        error_text(OpticalImageError::ResourceLimit),
        "the picture is too large for the analysis"
    );
    assert_eq!(error_text(OpticalImageError::Cancelled), "cancelled");
}

fn one_pixel_map() -> OpticalImage {
    OpticalImage {
        width: 1,
        height: 1,
        samples: 4,
        fire_computed: false,
        scint_computed: false,
        energy_computed: true,
        // x + y = 1: off the 7-pixel hatch, so the palette color is unshaded.
        origin: [1, 0],
        pixels: vec![OpticalPixel {
            hits: 4,
            classes: [4, 0, 0, 0],
            ..OpticalPixel::default()
        }],
        total: OpticalPixel::default(),
    }
}

fn windowing_only() -> OpticalPresentation {
    OpticalPresentation {
        layers: [true, false, false, false],
        opacity: 1.0,
        map_mode: false,
        high_contrast: false,
        scintillation: false,
    }
}

fn composed(color_space: ColorSpace) -> [u8; 4] {
    let mut pixel = [0, 0, 0, 255];
    compose_tile_rows(&mut pixel, &one_pixel_map(), windowing_only(), color_space);
    pixel
}

#[test]
fn palette_conversion_is_identity_for_srgb_and_moves_primaries_for_display_p3() {
    let srgb = composed(ColorSpace::Srgb);
    assert_eq!(srgb, [0, 166, 255, 255], "the windowing palette byte");

    let p3 = composed(ColorSpace::DisplayP3);
    assert!(
        p3[0] > 0,
        "sRGB cyan has a red component in the wider gamut"
    );
    assert_ne!(p3[..3], srgb[..3]);
    assert_eq!(p3[3], 255);

    let aces = composed(ColorSpace::AcesCg);
    assert!(
        aces[1] < srgb[1],
        "a linear transfer encodes the mid green lower than sRGB: {aces:?} vs {srgb:?}"
    );
}

#[test]
fn the_diagnostic_palette_is_converted_as_before() {
    // The sRGB color, then what it becomes in Display P3 and in Rec.2020.
    let table: [[[u8; 3]; 3]; 10] = [
        [[200, 40, 40], [184, 56, 49], [154, 54, 33]],
        [[16, 185, 129], [85, 182, 133], [102, 170, 122]],
        [[244, 63, 94], [225, 79, 98], [196, 78, 82]],
        [[245, 158, 11], [233, 162, 59], [211, 156, 46]],
        [[168, 85, 247], [157, 89, 239], [142, 83, 235]],
        [[148, 163, 184], [151, 163, 182], [144, 152, 174]],
        [[241, 245, 249], [242, 245, 249], [241, 244, 248]],
        [[0, 0, 0], [0, 0, 0], [0, 0, 0]],
        [[255, 255, 255], [255, 255, 255], [255, 255, 255]],
        [[90, 90, 90], [90, 90, 90], [75, 75, 75]],
    ];
    for [srgb, p3, rec2020] in table {
        for (space, expected) in [(ColorSpace::DisplayP3, p3), (ColorSpace::Rec2020, rec2020)] {
            let mut overlay = [srgb[0], srgb[1], srgb[2], 255];
            to_display_space(&mut overlay, space);
            assert_eq!(overlay[..3], expected, "{space:?}: {srgb:?}");
        }
    }
}

#[test]
fn transparent_overlay_pixels_are_not_converted() {
    let mut overlay = [9, 8, 7, 0, 0, 166, 255, 255];
    to_display_space(&mut overlay, ColorSpace::DisplayP3);
    assert_eq!(overlay[..4], [9, 8, 7, 0]);
    assert_ne!(overlay[4..7], [0, 166, 255]);
}
