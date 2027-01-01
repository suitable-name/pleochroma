//! The row menu's "Edit...": a stored job's size, samples or taps, color space, denoise,
//! material and file name, saved in one commit.
//!
//! The dialog is seeded from the job's stored scene and shows the choices of the JOB's engine.
//! What saving does to the job is `still_queue`'s (the shared Save table); a refused value keeps
//! the dialog open with what was typed and says why.

use std::rc::Rc;

use pleochroma::optics::materials::GemMaterial;
use pleochroma_web_core::{
    display::MAX_DENOISE_PIXELS,
    scene::library_physics_color,
    settings::material_options,
    still_queue::{
        plan::{Command, EditChange, Refusal, StillValues},
        record::StillScene,
    },
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::{
    CommitError, Jobs,
    actions::{Pending, Target, ask_render_again, gone, read_scene, refuse, set_mode},
    commit, load_view::linked_material_without_catalog_host, push, report,
};
use crate::{
    StillEditModel, StillJobsModel,
    app::{Ctx, state::WebApp},
    render::still_run,
    storage::LocalFuture,
};

/// The material list the dialog was opened with.
#[derive(Debug, Clone)]
pub(super) struct Seed {
    materials: Vec<String>,
    /// The entry that keeps the job's material.
    kept: i32,
}

/// Whether the library's material of the job's name is no longer the one frozen in the job.
pub(super) fn material_changed(app: &WebApp, scene: &StillScene) -> bool {
    let material = &scene.spec.material;
    let named = |held: &&GemMaterial| held.name == material.name;
    let Some(frozen) = material.custom_materials.iter().find(named) else {
        return false;
    };
    let current = app.custom_materials.iter().find(named);
    let color = library_physics_color(&app.custom_records, &material.name);
    // Compared as stored: the job's record holds exactly this form.
    let was = serde_json::to_value((Some(frozen), &material.physics_color)).ok();
    let is = serde_json::to_value((current, &color)).ok();
    was != is
}

/// A stored typed material and any current library namesakes need distinct choices.
fn stored_material_label(name: &str, materials: &[String]) -> String {
    let label = format!("{name} (stored in this job)");
    let listed = |candidate: &str| {
        materials
            .iter()
            .any(|option| option.eq_ignore_ascii_case(candidate))
    };
    if !listed(&label) {
        return label;
    }
    let mut suffix = 2;
    loop {
        let numbered = format!("{label} {suffix}");
        if !listed(&numbered) {
            return numbered;
        }
        suffix += 1;
    }
}

/// The dialog's materials and the entry that keeps the job's. A frozen material the browser's
/// list no longer holds as it is comes first, under its frozen name.
fn materials(app: &WebApp, scene: &StillScene) -> Seed {
    let mut materials = material_options(&app.custom_materials);
    let material = &scene.spec.material;
    let name = &material.name;
    let typed_or_missing = linked_material_without_catalog_host(material);
    let listed = materials
        .iter()
        .position(|option| option == name)
        .filter(|_| !typed_or_missing && !material_changed(app, scene));
    let kept = listed.unwrap_or_else(|| {
        let label = if typed_or_missing
            && materials
                .iter()
                .any(|option| option.eq_ignore_ascii_case(name))
        {
            stored_material_label(name, &materials)
        } else {
            name.clone()
        };
        materials.insert(0, label);
        0
    });
    Seed {
        materials,
        kept: i32::try_from(kept).unwrap_or(0),
    }
}

/// Fills the dialog from the job's stored scene, unless the menu was closed meanwhile.
fn show(ctx: Ctx, jobs: Jobs, target: Target) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        let scene = match read_scene(target.id).await {
            Ok(scene) => scene,
            Err(reason) => {
                set_mode(&ctx, 0);
                return refuse(&ctx, "edit the job", &reason);
            }
        };
        let Some(ui) = ctx.ui.upgrade() else {
            return;
        };
        let window = ui.global::<StillJobsModel>();
        let name = {
            let state = jobs.borrow();
            if state.menu.target != Some(target) || window.get_menu_mode() != 1 {
                return;
            }
            state.queue.row(target.id).map(|row| row.file_name.clone())
        };
        let Some(name) = name else {
            return;
        };
        let seed = materials(&ctx.state.borrow(), &scene);
        let model = ui.global::<StillEditModel>();
        let list: Vec<SharedString> = seed.materials.iter().map(Into::into).collect();
        model.set_ray(scene.engine.is_ray());
        model.set_width(scene.spec.width.cast_signed());
        model.set_height(scene.spec.height.cast_signed());
        model.set_samples(scene.samples.cast_signed());
        model.set_ray_taps(i32::from(scene.engine.ray.aa_taps));
        model.set_color_space(scene.color_space);
        model.set_denoise(scene.denoise);
        model.set_materials(ModelRc::from(Rc::new(VecModel::from(list))));
        model.set_material_index(seed.kept);
        model.set_file_name(name.into());
        model.set_denoise_limit(i32::try_from(MAX_DENOISE_PIXELS).unwrap_or(i32::MAX));
        model.set_error(SharedString::new());
        jobs.borrow_mut().menu.edit = Some(seed);
        set_mode(&ctx, 2);
    })
}

/// "Edit...".
pub(super) fn open(ctx: &Ctx, jobs: &Jobs) {
    let Some(target) = jobs.borrow().menu.target else {
        return;
    };
    if gone(ctx, jobs, target.id) {
        return set_mode(ctx, 0);
    }
    push(jobs, show(ctx.clone(), Rc::clone(jobs), target));
}

/// Closes the dialog the save came from.
fn close(ctx: &Ctx, jobs: &Jobs) {
    if jobs.borrow().menu.target.is_none() {
        set_mode(ctx, 0);
    }
}

/// Says why the save was refused in the dialog, which stays open with what was typed; when it
/// is closed already, in a message.
fn keep(ctx: &Ctx, jobs: &Jobs, target: Target, sentence: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let open = ui.global::<StillJobsModel>().get_menu_mode() == 2;
    if open && jobs.borrow().menu.target.is_none() {
        jobs.borrow_mut().menu.target = Some(target);
        ui.global::<StillEditModel>().set_error(sentence.into());
    } else {
        refuse(ctx, "change the job", sentence);
    }
}

/// Saves `values` for the job, with `material` resolved as Copy to Materials resolves one.
pub(super) fn save(
    ctx: Ctx,
    jobs: Jobs,
    target: Target,
    (mut values, material): (Box<StillValues>, Option<String>),
    confirmed: bool,
) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        if gone(&ctx, &jobs, target.id) {
            return close(&ctx, &jobs);
        }
        let current = match read_scene(target.id).await {
            Ok(scene) => Box::new(scene),
            Err(reason) => return keep(&ctx, &jobs, target, &reason),
        };
        if let Some(name) = material {
            match still_run::in_material(&ctx, &current, &name) {
                Ok(captured) => values.material = Some(Box::new(captured.scene.spec.material)),
                Err(reason) => return keep(&ctx, &jobs, target, &format!("{name}: {reason}")),
            }
        }
        let command = Command::Edit {
            id: target.id,
            scene_revision: target.scene_revision,
            change: Box::new(EditChange::Values {
                current,
                values: values.clone(),
                confirmed,
            }),
        };
        match commit(&ctx, &jobs, command).await {
            Ok(_) => close(&ctx, &jobs),
            Err(CommitError::Refused(Refusal::ConfirmationNeeded)) if !confirmed => {
                ask_render_again(&ctx, &jobs, target.id, Pending::Values { target, values });
            }
            Err(CommitError::Refused(refusal @ (Refusal::Invalid(_) | Refusal::MissingMap))) => {
                keep(&ctx, &jobs, target, &refusal.to_string());
            }
            Err(CommitError::Storage(reason)) => {
                let sentence = format!("The change could not be saved: {reason}");
                report(&ctx, &CommitError::Storage(reason));
                keep(&ctx, &jobs, target, &sentence);
            }
            Err(error) => {
                report(&ctx, &error);
                close(&ctx, &jobs);
            }
        }
    })
}

/// "Save": reads the dialog. The dialog stays until the commit is in; a second press while it
/// is on its way does nothing.
fn apply(ctx: &Ctx, jobs: &Jobs) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let taken = {
        let mut state = jobs.borrow_mut();
        let target = state.menu.target.take();
        target.zip(state.menu.edit.clone())
    };
    let Some((target, seed)) = taken else {
        return;
    };
    if gone(ctx, jobs, target.id) {
        return set_mode(ctx, 0);
    }
    let model = ui.global::<StillEditModel>();
    model.set_error(SharedString::new());
    let chosen = model.get_material_index();
    let material = (chosen != seed.kept)
        .then(|| {
            usize::try_from(chosen)
                .ok()
                .and_then(|at| model.get_materials().row_data(at))
        })
        .flatten()
        .map(|name| name.to_string());
    let ray = model.get_ray();
    let unsigned = |value: i32| u32::try_from(value).unwrap_or(0);
    let values = Box::new(StillValues {
        width: Some(unsigned(model.get_width())),
        height: Some(unsigned(model.get_height())),
        samples: (!ray).then(|| unsigned(model.get_samples())),
        ray_taps: ray
            .then(|| u8::try_from(model.get_ray_taps()).ok())
            .flatten(),
        color_space: Some(model.get_color_space()),
        denoise: (!ray).then(|| model.get_denoise()),
        material: None,
        file_name: Some(model.get_file_name().to_string()),
    });
    let step = save(
        ctx.clone(),
        Rc::clone(jobs),
        target,
        (values, material),
        false,
    );
    push(jobs, step);
}

/// Wires the dialog's Save.
pub(super) fn wire(ctx: &Ctx, jobs: &Jobs, model: &StillEditModel<'_>) {
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_apply(move || apply(&c, &j));
}
