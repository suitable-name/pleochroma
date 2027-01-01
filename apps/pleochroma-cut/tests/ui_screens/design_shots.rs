//! The shots of the Design place's one side panel: its four tabs with the picture beside them, the
//! panel folded to its rail, and a library design shown view-only because the open design has
//! unsaved changes.

use crate::{
    frame::{ScreenRect, place_rect},
    kit::Sc,
    nav::{CROWN_TIER, FVS, STUDIO},
    support::{app::pump, reach},
};
use pleochroma_cut::{ManipulateModel, SettingsModel, harness_support};
use pleochroma_cut_test_support::shot_rules::default_quality_shown;
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::screenshot::Shot;

/// The Design place with tab `tab` of the side panel open (0 Tiers, 1 Stone, 2 Lighting,
/// 3 Render), cropped to the picture and the panel. The picture is Path-Traced when `traced`, else
/// Solid. `before` puts the state the picture shows on top of the framed stone.
fn place_on(
    sc: &Sc<'_, '_>,
    tab: i32,
    traced: bool,
    before: impl FnOnce(&Sc<'_, '_>) -> Result<(), String>,
) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.show_panel(tab);
    if traced {
        sc.set_view_mode(1)?;
        sc.fit_camera()?;
        sc.wait_live()?;
    } else {
        sc.set_view_mode(0)?;
        sc.fit_camera()?;
    }
    before(sc)?;
    pump(500);
    if tab == 3 {
        let ui = sc.ui();
        let settings = ui.global::<SettingsModel>();
        default_quality_shown(
            settings.get_quality_preset_index(),
            settings.get_target_samples_count(),
            [sc.first_resolution.get(), settings.get_resolution_index()],
        )?;
    }
    let shot = sc.snap_main()?;
    Ok(place_rect(&sc.view())?.crop(&shot))
}

/// `design_tiers.png`: the Design place on the Tiers tab, a crown tier selected.
///
/// # Errors
///
/// The design does not open, it has no such crown tier, the tier's handles do not come, or the
/// picture and the panel are not on screen.
pub fn tiers(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    place_on(sc, 0, false, |sc| {
        sc.select_tier(CROWN_TIER)?;
        let ui = sc.ui();
        let manipulate = ui.global::<ManipulateModel>();
        reach(
            "the handles of the selected tier",
            Duration::from_secs(30),
            || manipulate.get_handles_visible(),
        )
        .map_err(|error| format!("{error}: {}", harness_support::handles_hidden_reason(&ui)))
    })
}

/// `design_stone.png`: the Design place on the Stone tab.
///
/// # Errors
///
/// As [`tiers`].
pub fn stone(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    place_on(sc, 1, false, |_| Ok(()))
}

/// `design_lighting.png`: the Design place on the Lighting tab, Path-Traced and settled.
///
/// # Errors
///
/// As [`tiers`].
pub fn lighting(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    place_on(sc, 2, true, |_| Ok(()))
}

/// `design_render.png`: the Design place on the Render tab.
///
/// # Errors
///
/// As [`tiers`].
pub fn render(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    place_on(sc, 3, false, |_| Ok(()))
}

/// `design_panel_folded.png`: the side panel folded to its rail, the picture taking the room.
///
/// # Errors
///
/// The design does not open, or the picture and the rail are not on screen.
pub fn folded(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(0)?;
    sc.fold_panel();
    sc.fit_camera()?;
    pump(500);
    let shot = sc.snap_main()?;
    Ok(place_rect(&sc.view())?.crop(&shot))
}

/// `design_view_only.png`: a library design shown view-only on the Tiers tab, with the line that
/// says why and its two buttons.
///
/// # Errors
///
/// The designs do not open, or the library design is not held back from the editor.
pub fn view_only(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.show_view_only(FVS, STUDIO)?;
    sc.show_panel(0);
    sc.fit_camera()?;
    pump(500);
    let shot = sc.snap_main()?;
    Ok(place_rect(&sc.view())?.crop(&shot))
}
