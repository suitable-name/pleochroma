//! Privacy-checked screenshots of a failed tutorial's visible state.

use crate::{
    capture_files::{CaptureFiles, Category},
    config::Config,
    debug_images,
};
use image::ExtendedColorType;
use pleochroma_cut::{MainWindow, harness_support};
use uiprobe::screenshot::{self, Shot};

/// Captures every shown window of the app, named as `harness_support::shown_windows` names them
/// (`main`, `help`, `rough-planner`, ...).
///
/// The privacy scan runs over every shown window and the visible toast before any image is
/// captured. Errors deliberately omit paths and UI text; a private-text error says "private text".
pub fn capture_windows(ui: &MainWindow, cfg: &Config) -> Result<Vec<(String, Shot)>, String> {
    capture_windows_for(ui, &cfg.private_words)
}

/// [`capture_windows`] with the private words themselves (debug mode keeps those, not the
/// `Config`, so it can capture from inside an input call).
pub fn capture_windows_for(
    ui: &MainWindow,
    private_words: &[String],
) -> Result<Vec<(String, Shot)>, String> {
    let images = harness_support::capture_checked(ui, private_words, shoot)?;
    Ok(images
        .into_iter()
        .map(|(name, shot)| (name.to_owned(), shot))
        .collect())
}

fn shoot(window: &harness_support::ShownWindow) -> Result<Shot, String> {
    screenshot::capture(window.window())
        .map_err(|_| format!("could not capture the {} window", window.label))
}

fn write_failure_picture(
    files: &mut CaptureFiles,
    window: &str,
    shot: &Shot,
) -> Result<(), String> {
    let file = files
        .create(&format!("{window}.png"))
        .map_err(|_| format!("could not create the {window} failure screenshot"))?;
    let mut pixels = Vec::with_capacity(shot.pixels().len() * 3);
    for pixel in shot.pixels() {
        pixels.extend_from_slice(&[pixel.r, pixel.g, pixel.b]);
    }
    debug_images::write_png(
        file,
        &pixels,
        (shot.width(), shot.height()),
        ExtendedColorType::Rgb8,
    )
    .map_err(|_| format!("could not write the {window} failure screenshot"))
}

/// Captures the main window and any open tutorial secondary windows for a failed run.
///
/// The privacy scan runs over every open window and the visible toast before any image is
/// captured or any output directory is created. Errors deliberately omit paths and UI text.
pub fn save_failure(ui: &MainWindow, cfg: &Config, id: &str) -> Result<(), String> {
    let files = harness_support::save_checked(
        ui,
        &cfg.private_words,
        shoot,
        || {
            CaptureFiles::reserve(&cfg.out_dir, Category::Failures, id)
                .map_err(|_| "could not reserve a failure screenshot folder".to_owned())
        },
        |files, window, shot| write_failure_picture(files, window, &shot),
    )?;
    println!(
        "tutorial-videos: failure capture: failures/{}",
        files.run_name()
    );
    Ok(())
}
