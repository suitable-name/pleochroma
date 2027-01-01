//! A start with a damaged library material warns about it and keeps the saved selection.

use super::super::existing_install;
use crate::support::{Ctx, SettingsSeed, app::pump};
use pleochroma_cut::harness_support;
use pleochroma_vault::db::sqlite::{CustomMaterialParams, Database};
use std::{fs, path::Path};

/// The settings of an existing install whose saved material is the damaged one.
const SETTINGS_NAMING_GARNET: &str =
    "[settings]\nselected_material = \"My Garnet\"\n\n[settings.update_check]\nenabled = false\n";

/// Writes a library holding the material "My Garnet" with a value that cannot be decoded.
fn damaged_library(path: &Path) -> Result<(), String> {
    let folder = path.parent().ok_or("the library file has no folder")?;
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let db = Database::new(path.to_str()).map_err(|error| format!("{error:#}"))?;
    db.save_custom_material(&CustomMaterialParams {
        name: "My Garnet",
        refractive_index: 1.76,
        dispersion: 0.02,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .map_err(|error| format!("{error:#}"))?;
    drop(db);
    rusqlite::Connection::open(path)
        .and_then(|connection| {
            connection.execute_batch("UPDATE custom_gem_materials SET refractive_index = 'broken';")
        })
        .map_err(|error| error.to_string())
}

/// Fails if a start with a damaged material calls the saved one deleted, or forgets it.
pub(super) fn the_start_says_that_a_material_is_damaged(ctx: &mut Ctx<'_>) {
    let mark = harness_support::message_mark();
    let seed = SettingsSeed::Raw(SETTINGS_NAMING_GARNET.to_owned());
    let launched = ctx.app.relaunch_with(ctx.profile, &seed, |_| {
        damaged_library(&harness_support::database_path())
    });
    if let Err(error) = launched {
        ctx.expect(false, "own-material-relaunch", error);
        return;
    }
    // Waits for the warning and dismisses it: the health check reports a warning left on screen.
    ctx.expect_message(
        mark,
        "warning",
        "The material 'My Garnet' in your library is damaged and was left out.",
    );
    pump(1000);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        !said
            .iter()
            .any(|message| message.text.contains("no longer exists")),
        "own-material-damaged-start",
        format!("{said:?}"),
    );
    ctx.check_health("a start with a damaged material");
    ctx.app.shutdown();
    let stored = fs::read_to_string(harness_support::settings_path()).unwrap_or_default();
    ctx.expect(
        stored.contains("My Garnet"),
        "own-material-damaged-setting",
        format!("the settings file holds {stored:?}"),
    );
    // A fresh start without the damaged library, which would warn again.
    if let Err(error) = ctx.app.relaunch(ctx.profile, &existing_install()) {
        ctx.expect(false, "own-material-relaunch", error);
    }
}
