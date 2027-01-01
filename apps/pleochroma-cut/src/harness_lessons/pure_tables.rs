//! The video harness' own data tables and the checks that tie them to the guide catalogue.
//!
//! Pure (no window), so that the app library unit-tests them (`pure_tables_tests.rs`);
//! `tutorial_videos` itself has `harness = false` and runs no `#[test]`. The recorder runs [`check_guide`] before it films a guide, so a stale table fails
//! that video with the reason instead of going wrong halfway.

use super::{film_command::FilmCommand, targets};
#[cfg(feature = "ui-harness")]
use crate::harness_routes::table::{Key, Step, event_route, goal_name, route};
#[cfg(feature = "ui-harness")]
use pleochroma_editor::guide::Goal;
use pleochroma_editor::guide::{Guide, Perform};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// The lesson registry (guide id, step index and title of every scripted step, and the guides a
/// script module routes whole) lives in the app crate, where the UI harness imports it too.
pub use super::{MODULE_SCRIPTED, SCRIPTED};

/// What is wrong between a module-scripted guide's step titles and the guide's own steps: a
/// step that was added, removed, moved or retitled, each named by its index and title.
///
/// # Errors
///
/// The first difference, as a sentence.
pub fn module_steps_match(id: &str, scripted: &[&str], actual: &[&str]) -> Result<(), String> {
    for (index, title) in scripted.iter().enumerate() {
        match actual.get(index) {
            None => {
                return Err(format!(
                    "{id}: step {index} ({title:?}) is routed by its script module but the guide no longer has it"
                ));
            }
            Some(found) if found != title => {
                return Err(format!(
                    "{id}: step {index} is now titled {found:?}, its script module was written for {title:?}"
                ));
            }
            Some(_) => {}
        }
    }
    if let Some(extra) = actual.get(scripted.len()) {
        return Err(format!(
            "{id}: step {} ({extra:?}) has no route in its script module",
            scripted.len()
        ));
    }
    Ok(())
}

/// Where a guide's output files go: one folder per guide.
///
/// The folder is relative to the profile's working directory, so two guides that save or export the same file name never meet and no frame or
/// toast can show an absolute path.
#[must_use]
pub fn output_path(guide_id: &str, file: &str) -> PathBuf {
    PathBuf::from("tutorial-output").join(guide_id).join(file)
}

/// The path of `file` for the lesson `guide_id` below `root` (empty: the working directory).
///
/// Its folder exists afterwards; the file is left as it is.
///
/// # Errors
///
/// The folder cannot be made.
pub fn lesson_output(root: &Path, guide_id: &str, file: &str) -> Result<PathBuf, String> {
    let path = root.join(output_path(guide_id, file));
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("create the output folder of {guide_id}: {e}"))?;
    }
    Ok(path)
}

/// Removes everything the lesson `guide_id` wrote below `root`.
///
/// A folder that is not there is no error.
///
/// # Errors
///
/// `guide_id` is empty, or the folder cannot be removed.
pub fn clear_lesson_output(root: &Path, guide_id: &str) -> Result<(), String> {
    if guide_id.is_empty() {
        return Err("an output folder needs a lesson id".to_owned());
    }
    let inside = root.join(output_path(guide_id, "x"));
    let Some(folder) = inside.parent() else {
        return Ok(());
    };
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(format!("empty the output folder of {guide_id}: {e}"))
        }
        _ => Ok(()),
    }
}

/// Why `goal` cannot be driven by the director for `step`, which has neither a script nor a
/// recipe.
///
/// It is the first thing the goal waits for that the shared table has no route for in this step;
/// `None` when every part has its route.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn recipe_gap(step: Step<'_>, goal: &Goal) -> Option<String> {
    match goal {
        Goal::Manual => None,
        Goal::All(parts) | Goal::Any(parts) => {
            parts.iter().find_map(|part| recipe_gap(step, part))
        }
        Goal::Event(name) => event_route(name, step)
            .is_none()
            .then(|| format!("event {name:?} has no shared route (add one to harness_routes)")),
        other => {
            let name = goal_name(other);
            route(Key::Goal(name), step)
                .is_none()
                .then(|| format!("goal {name:?} has no shared route (add one to harness_routes)"))
        }
    }
}

fn walk_commands<'a>(perform: &'a Perform, out: &mut Vec<&'a str>) {
    match perform {
        Perform::Command(id) => out.push(id.as_str()),
        Perform::Sequence(parts) => parts.iter().for_each(|part| walk_commands(part, out)),
        _ => {}
    }
}

/// Checks the typed registries ([`SCRIPTED`], [`MODULE_SCRIPTED`]) against `guide`.
///
/// Step by step: every outlined target has a row in the target table, every scripted step exists
/// at its index with its title, every recipe command has a route, and every step without a script
/// or recipe has a goal the director can drive.
///
/// The check of the routes runs only in a build with `ui-harness`: every recorder build, and the
/// step `ui-lib` of `scripts/run_all_checks.sh`.
///
/// # Errors
///
/// The first mismatch, as a sentence.
pub fn check_guide(guide: &Guide) -> Result<(), String> {
    let id = guide.id.as_str();
    for (index, step) in guide.steps.iter().enumerate() {
        let target = step.highlight_target.as_str();
        if !target.is_empty() && targets::target(target).is_none() {
            return Err(format!(
                "{id}: step {index} points at {target:?}, which has no row in harness_lessons/targets.rs"
            ));
        }
    }
    let module_steps = MODULE_SCRIPTED
        .iter()
        .find(|(name, _)| *name == id)
        .map(|&(_, steps)| steps);
    if let Some(steps) = module_steps {
        let actual: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        return module_steps_match(id, steps, &actual);
    }
    let table: Vec<(usize, &str)> = SCRIPTED
        .iter()
        .filter(|(name, _, _)| *name == id)
        .map(|&(_, index, title)| (index, title))
        .collect();
    for &(index, title) in &table {
        let step = guide.steps.get(index).ok_or_else(|| {
            format!(
                "{id}: scripted step {index} does not exist (the guide has {} steps)",
                guide.steps.len()
            )
        })?;
        if step.title != title {
            return Err(format!(
                "{id}: step {index} is now titled {:?}, its script was written for {title:?}",
                step.title
            ));
        }
    }
    for (index, step) in guide.steps.iter().enumerate() {
        if let Some(perform) = &step.perform {
            let mut commands = Vec::new();
            walk_commands(perform, &mut commands);
            if let Some(unknown) = commands
                .into_iter()
                .find(|command| FilmCommand::by_id(command).is_none())
            {
                return Err(format!(
                    "{id}: step {index} runs command {unknown:?}, which film_command cannot film"
                ));
            }
        }
        // The routes exist in a `ui-harness` build only, which every recorder build is.
        #[cfg(feature = "ui-harness")]
        if !table.iter().any(|&(at, _)| at == index)
            && !step.is_manual()
            && step.perform.is_none()
            && let Some(gap) = recipe_gap(
                Step {
                    lesson: id,
                    title: &step.title,
                },
                &step.goal,
            )
        {
            return Err(format!("{id}: step {index} ({:?}): {gap}", step.title));
        }
    }
    Ok(())
}
