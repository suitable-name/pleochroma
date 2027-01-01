//! The Tools page: render a scene file to a PNG on this computer, and the command that runs this
//! coordinator without the window.
//!
//! The render runs the one-shot `render` command ([`crate::render_cmd::run_typed`]) on its own
//! thread, so the window stays usable. Cancel sets its flag and the page says "Cancelling" until
//! the render ends. The command reports no progress, so the page shows the time spent. The
//! headless command is built from the same settings the window starts `serve` with
//! ([`crate::settings::CoordinatorSettings::serve_args`]) and starts with this executable's path
//! and `--config <settings file>`, so a headless `serve` reads the same name, discovery and
//! storage choices; it holds file paths and addresses only, never a token or a key (the words
//! of the command are in `tools_command.rs`).

use crate::{
    blocks::thread_start::{SystemThreads, spawn_named},
    cli::{ComputeMode, RenderArgs},
    control::backend::CoordinatorStatus,
    gui::{
        app::{ActiveBackend, AppWindow, ToolsState},
        pages::{
            self,
            picker::{self, Kind, Request},
            tools_command::headless_command,
            tools_output::{
                Overwrite, RAY_SAMPLES, SampleMemory, names_a_folder, overwrite_question,
                overwrite_step, picture_for_scene, picture_path, status_line,
            },
        },
        util::{
            clipboard_thread, opener,
            text::elapsed_text,
            timer,
            work::{could_not_start, off_ui_thread, start_work},
        },
    },
    render_cmd::RenderFault,
    settings::CoordinatorSettings,
};
use slint::{ComponentHandle, SharedString};
use std::{
    cell::{Cell, RefCell},
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// How many feed ticks "Copied" stays up.
const NOTICE_TICKS: u32 = 3;

thread_local! {
    /// The picture the owner agreed to replace (Render pressed a second time); `None` otherwise.
    static REPLACE_OK: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// The sample count each engine had last.
    static SAMPLES: RefCell<SampleMemory> = RefCell::new(SampleMemory::new());
    /// Whether Cancel was pressed on the render that runs.
    static CANCELLING: Cell<bool> = const { Cell::new(false) };
    /// The settings the command on the page was built from; `None` until the first look.
    static LAST_SETTINGS: RefCell<Option<CoordinatorSettings>> = const { RefCell::new(None) };
    /// Whether a render is being checked (its files are looked at off the UI thread).
    static CHECKING: Cell<bool> = const { Cell::new(false) };
    /// When the running render started; `None` while idle.
    static STARTED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The running render's cancel flag; `None` while idle.
    static CANCEL: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    /// Feed ticks until "Copied" goes away.
    static NOTICE_LEFT: Cell<u32> = const { Cell::new(0) };
}

/// Connects the Tools page to the render command and fills in the headless command.
///
/// Page contract: called once by `gui::app::run_with_instance`. The page needs nothing from the backend: the
/// render is local and the command comes from the settings.
pub fn wire(window: &AppWindow, _backend: &ActiveBackend) {
    let state = window.global::<ToolsState>();
    state.set_loaded(true);

    wire_pickers(window);
    wire_actions(window);

    refresh_command(&state);
    // The one status feed ticks the page, and only while it is shown. The snapshot is not read:
    // the page lives on the settings and its own render.
    let weak = window.as_weak();
    timer::register_page(
        pages::TOOLS,
        Rc::new(move |_status: &CoordinatorStatus| {
            if let Some(window) = weak.upgrade() {
                tick(&window.global::<ToolsState>());
            }
        }),
    );
}

/// Shows the problem of a file dialog that could not open.
fn picker_failed(weak: &slint::Weak<AppWindow>, started: Result<(), String>) {
    if let (Err(reason), Some(window)) = (started, weak.upgrade()) {
        window.global::<ToolsState>().set_error(reason.into());
    }
}

/// The reason a picker answer is not applied, or `None` when it may be. A render in flight owns
/// the fields, so a late answer must not change them under it.
fn picker_refusal(rendering: bool) -> Option<&'static str> {
    rendering.then_some("A render is running. Wait for it to finish before choosing a file.")
}

/// The answer of the scene file dialog: the scene is taken over, unless a render runs.
pub fn scene_picked(window: &AppWindow, path: &Path) {
    let state = window.global::<ToolsState>();
    match picker_refusal(state.get_rendering()) {
        Some(reason) => state.set_error(reason.into()),
        None => scene_chosen(window, path),
    }
}

/// The answer of the picture file dialog: the picture's path is taken over, unless a render
/// runs.
pub fn out_picked(window: &AppWindow, path: &Path) {
    let state = window.global::<ToolsState>();
    match picker_refusal(state.get_rendering()) {
        Some(reason) => state.set_error(reason.into()),
        None => state.set_out_path(shared(&picture_path(path.to_path_buf()))),
    }
}

/// Wires the two file dialogs; each runs on a helper thread and fills its field when it ends.
fn wire_pickers(window: &AppWindow) {
    let state = window.global::<ToolsState>();
    state.on_browse_scene({
        let weak = window.as_weak();
        move || {
            let request =
                Request::new(Kind::OpenFile, "Choose a scene file").filter("Scene file", &["json"]);
            let started = picker::pick(&weak, &request, |window, path| {
                scene_picked(window, &path);
            });
            picker_failed(&weak, started);
        }
    });
    state.on_browse_out({
        let weak = window.as_weak();
        move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let current = PathBuf::from(window.global::<ToolsState>().get_out_path().as_str());
            let mut request =
                Request::new(Kind::SaveFile, "Save the picture as").filter("PNG picture", &["png"]);
            if let Some(dir) = current.parent() {
                request = request.start_in(dir);
            }
            if let Some(name) = current.file_name().and_then(std::ffi::OsStr::to_str) {
                request = request.file_name(name);
            }
            let started = picker::pick(&weak, &request, |window, path| {
                out_picked(window, &path);
            });
            picker_failed(&weak, started);
        }
    });
}

/// Wires the engine choice, the render buttons, the picture buttons and Copy command.
fn wire_actions(window: &AppWindow) {
    let state = window.global::<ToolsState>();
    state.on_engine_picked({
        let weak = window.as_weak();
        move |engine| {
            if let Some(window) = weak.upgrade() {
                engine_chosen(&window.global::<ToolsState>(), engine);
            }
        }
    });
    state.on_start_render({
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                start_render(&window);
            }
        }
    });
    state.on_cancel_render({
        let weak = window.as_weak();
        move || {
            let asked = CANCEL.with(|slot| {
                slot.borrow().as_ref().is_some_and(|flag| {
                    flag.store(true, Ordering::Relaxed);
                    true
                })
            });
            if asked && let Some(window) = weak.upgrade() {
                // The GPU start and the shader build cannot be interrupted: say so from the click.
                CANCELLING.with(|cancelling| cancelling.set(true));
                show_render_time(&window.global::<ToolsState>());
            }
        }
    });
    state.on_open_picture({
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                let path = window.global::<ToolsState>().get_result_path();
                open_path(PathBuf::from(path.as_str()));
            }
        }
    });
    state.on_show_folder({
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                let path = window.global::<ToolsState>().get_result_path();
                show_in_folder(PathBuf::from(path.as_str()));
            }
        }
    });
    state.on_copy_command({
        let weak = window.as_weak();
        move || {
            if let Some(window) = weak.upgrade() {
                let state = window.global::<ToolsState>();
                let text = state.get_command();
                if text.is_empty() {
                    return;
                }
                // The copy runs on the clipboard thread; the notice follows when it is done.
                let started =
                    clipboard_thread::copy_text(&weak, text.to_string(), |window, result| {
                        copied(&window.global::<ToolsState>(), result.is_ok());
                    });
                if started.is_err() {
                    copied(&state, false);
                }
            }
        }
    });
}

/// The copy ended: say so, and let the notice go after a few ticks when it worked.
fn copied(state: &ToolsState<'_>, worked: bool) {
    let notice = if worked {
        NOTICE_LEFT.with(|left| left.set(NOTICE_TICKS));
        "Copied"
    } else {
        "The clipboard is not available."
    };
    state.set_copy_notice(notice.into());
}

/// Shows "Rendering… 12 s" (or "Cancelling… 12 s") while a render runs.
fn show_render_time(state: &ToolsState<'_>) {
    if state.get_rendering()
        && let Some(started) = STARTED.with(Cell::get)
    {
        let spent = elapsed_text(started.elapsed().as_secs());
        let cancelling = CANCELLING.with(Cell::get);
        state.set_status(status_line(cancelling, &spent).into());
    }
}

/// One feed tick: the time spent, the notice, and the command when the settings changed.
fn tick(state: &ToolsState<'_>) {
    show_render_time(state);
    let now = crate::settings::current();
    if LAST_SETTINGS.with(|last| settings_changed(&mut last.borrow_mut(), &now)) {
        show_command(state, &now);
    }
    NOTICE_LEFT.with(|left| {
        let ticks = left.get();
        if ticks > 0 {
            left.set(ticks - 1);
            if ticks == 1 {
                state.set_copy_notice(SharedString::new());
            }
        }
    });
}

/// Whether `now` differs from the settings the page last looked at; remembers `now`.
fn settings_changed(last: &mut Option<CoordinatorSettings>, now: &CoordinatorSettings) -> bool {
    if last.as_ref() == Some(now) {
        return false;
    }
    *last = Some(now.clone());
    true
}

/// Builds the command from the settings now in use and writes it into the page.
fn refresh_command(state: &ToolsState<'_>) {
    let now = crate::settings::current();
    LAST_SETTINGS.with(|last| *last.borrow_mut() = Some(now.clone()));
    show_command(state, &now);
}

/// Writes the headless command of `settings` (or why there is none) into the page, only when it
/// changed.
fn show_command(state: &ToolsState<'_>, settings: &CoordinatorSettings) {
    let (command, problem) = match headless_command(settings) {
        Ok(command) => (command, String::new()),
        Err(problem) => (String::new(), problem),
    };
    if state.get_command().as_str() != command {
        state.set_command(command.into());
    }
    if state.get_command_problem().as_str() != problem {
        state.set_command_problem(problem.into());
    }
}

/// A scene file was chosen: fill in the output name now and the size the file carries when a
/// helper thread has read it (reading a file never happens on the UI thread).
fn scene_chosen(window: &AppWindow, path: &Path) {
    let state = window.global::<ToolsState>();
    state.set_scene_path(shared(path));
    if state.get_out_path().is_empty() {
        state.set_out_path(shared(&picture_for_scene(path)));
    }
    let scene = path.to_path_buf();
    let started = off_ui_thread(
        &window.as_weak(),
        "tools-scene-size",
        move || scene_size(&scene),
        |window, size| {
            if let Some((width, height)) = size {
                let state = window.global::<ToolsState>();
                state.set_width_text(width.to_string().into());
                state.set_height_text(height.to_string().into());
            }
        },
    );
    if let Err(e) = started {
        state.set_error(could_not_start(&e).into());
    }
}

/// The width and height a scene file carries, or `None` when it cannot be read or has none.
fn scene_size(path: &Path) -> Option<(u32, u32)> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let side = |key: &str| {
        value
            .get(key)?
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
    };
    Some((side("width")?, side("height")?))
}

/// A path as the text the window shows.
fn shared(path: &Path) -> SharedString {
    path.to_string_lossy().into_owned().into()
}

/// The engine changed: each engine keeps the sample count it had, and the Ray-Traced one is
/// always a count that engine takes.
fn engine_chosen(state: &ToolsState<'_>, engine: i32) {
    let current = state.get_samples_text().to_string();
    let next = SAMPLES.with(|memory| memory.borrow_mut().switched(engine == 1, &current));
    if next != current {
        state.set_samples_text(next.into());
    }
}

/// What the page holds for a render, copied out of the window so a helper thread can check it.
#[derive(Debug, Clone, Default)]
struct RenderForm {
    scene: String,
    out: String,
    width: String,
    height: String,
    samples: String,
    ray: bool,
    only_cpu: bool,
}

impl RenderForm {
    /// Reads the fields of the page.
    fn of(state: &ToolsState<'_>) -> Self {
        Self {
            scene: state.get_scene_path().trim().to_owned(),
            out: state.get_out_path().trim().to_owned(),
            width: state.get_width_text().to_string(),
            height: state.get_height_text().to_string(),
            samples: state.get_samples_text().to_string(),
            ray: state.get_engine() == 1,
            only_cpu: state.get_device() == 1,
        }
    }
}

/// Checks what was typed and turns it into the arguments of the `render` command. It looks at
/// files and folders, so it runs on a helper thread.
///
/// # Errors
///
/// A message in plain words naming the field that is wrong.
fn render_args(form: &RenderForm) -> Result<RenderArgs, String> {
    let scene = PathBuf::from(&form.scene);
    if form.scene.is_empty() {
        return Err("Choose a scene file first.".to_owned());
    }
    if !scene.is_file() {
        return Err("The scene file cannot be found. Choose it again.".to_owned());
    }
    if form.out.is_empty() {
        return Err("Choose where to save the picture.".to_owned());
    }
    if names_a_folder(&form.out) || Path::new(&form.out).is_dir() {
        return Err("Type a file name for the picture, not a folder.".to_owned());
    }
    let out = picture_path(PathBuf::from(&form.out));
    if out == scene {
        return Err("The picture needs its own file name, not the scene file's.".to_owned());
    }
    if let Some(dir) = out.parent().filter(|dir| !dir.as_os_str().is_empty())
        && !dir.is_dir()
    {
        return Err("The folder for the picture does not exist.".to_owned());
    }
    let number = |what: &str, text: &str| {
        text.trim()
            .parse::<u32>()
            .map_err(|_| format!("{what} must be a whole number."))
    };
    let width = number("The width", &form.width)?;
    let height = number("The height", &form.height)?;
    let samples = number("The samples", &form.samples)?;
    let ray = form.ray;
    if ray && !RAY_SAMPLES.contains(&samples) {
        return Err("The Ray-Traced engine takes 1, 4, 8 or 16 samples.".to_owned());
    }
    crate::render_cmd::check_render_params(width, height, samples)
        .map_err(crate::render_cmd::ParamFault::window_words)?;
    let settings = crate::settings::current();
    let threads = if settings.render_threads == 0 {
        settings.cpu_threads
    } else {
        settings.render_threads
    };
    Ok(RenderArgs {
        engine: Some(if ray {
            crate::cli::EngineChoice::Ray
        } else {
            crate::cli::EngineChoice::Path
        }),
        scene,
        out,
        width,
        height,
        samples,
        threads: usize::try_from(threads).unwrap_or(0),
        compute_mode: if form.only_cpu {
            ComputeMode::OnlyCpu
        } else {
            ComputeMode::Hybrid
        },
    })
}

/// Starts the render on its own thread; the result comes back through the event loop.
fn start_render(window: &AppWindow) {
    let state = window.global::<ToolsState>();
    if state.get_rendering() {
        return;
    }
    if CHECKING.with(Cell::get) {
        return;
    }
    state.set_error(SharedString::new());
    state.set_result_path(SharedString::new());
    let form = RenderForm::of(&state);
    CHECKING.with(|checking| checking.set(true));
    // The files and the folder are looked at on a helper thread; the render starts when it
    // has answered.
    let started = off_ui_thread(
        &window.as_weak(),
        "tools-render-check",
        move || {
            render_args(&form).map(|args| {
                let exists = args.out.exists();
                (args, exists)
            })
        },
        |window, checked| {
            CHECKING.with(|checking| checking.set(false));
            let state = window.global::<ToolsState>();
            match checked {
                Ok((args, exists)) => {
                    let step = REPLACE_OK
                        .with(|ok| overwrite_step(exists, ok.borrow().as_deref(), &args.out));
                    match step {
                        Overwrite::Go => {
                            REPLACE_OK.with(|ok| *ok.borrow_mut() = None);
                            begin_render(window, args);
                        }
                        Overwrite::Ask => {
                            state.set_error(overwrite_question(&args.out).into());
                            REPLACE_OK.with(|ok| *ok.borrow_mut() = Some(args.out));
                        }
                    }
                }
                Err(reason) => state.set_error(reason.into()),
            }
        },
    );
    if let Err(e) = started {
        CHECKING.with(|checking| checking.set(false));
        state.set_error(could_not_start(&e).into());
    }
}

/// The arguments are good: runs the render on its own thread.
fn begin_render(window: &AppWindow, args: RenderArgs) {
    let state = window.global::<ToolsState>();
    if state.get_rendering() {
        return;
    }
    state.set_out_path(shared(&args.out));
    let weak = window.as_weak();
    let cancel = Arc::new(AtomicBool::new(false));
    let thread_cancel = Arc::clone(&cancel);
    let spawned = spawn_named("tools-render", move || {
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
            crate::render_cmd::run_typed(&args, &thread_cancel)
        }))
        .unwrap_or_else(|_| {
            Err(RenderFault::Failed(
                "The render stopped unexpectedly.".to_owned(),
            ))
        });
        let out = args.out;
        // A closed window has nobody to tell; the picture is on disk either way.
        let _ = weak.upgrade_in_event_loop(move |window| {
            finish(&window.global::<ToolsState>(), outcome, &out);
        });
    });
    match spawned {
        Ok(_) => mark_running(&state, cancel),
        Err(e) => state.set_error(format!("The render could not start: {e}").into()),
    }
}

/// The page's state while a render runs; `cancel` is what Cancel sets.
fn mark_running(state: &ToolsState<'_>, cancel: Arc<AtomicBool>) {
    CANCEL.with(|slot| *slot.borrow_mut() = Some(cancel));
    STARTED.with(|started| started.set(Some(Instant::now())));
    CANCELLING.with(|cancelling| cancelling.set(false));
    state.set_rendering(true);
    state.set_status("Rendering… 0 s".into());
}

/// Puts the page into "a render runs" without a render and returns the flag Cancel sets (for
/// the window checks).
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn show_render_running(window: &AppWindow) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    mark_running(&window.global::<ToolsState>(), Arc::clone(&cancel));
    cancel
}

/// The render ended: show the picture or the reason it failed.
fn finish(state: &ToolsState<'_>, outcome: Result<(), RenderFault>, out: &Path) {
    STARTED.with(|started| started.set(None));
    CANCEL.with(|slot| *slot.borrow_mut() = None);
    CANCELLING.with(|cancelling| cancelling.set(false));
    state.set_rendering(false);
    state.set_status(SharedString::new());
    match outcome {
        Ok(()) => state.set_result_path(shared(out)),
        Err(RenderFault::Cancelled) => state.set_status("Render cancelled".into()),
        Err(fault) => state.set_error(fault.window_words().into()),
    }
}

/// Runs `job` on a helper thread: starting a program can block, so never on the UI thread.
fn in_background(name: &str, job: impl FnOnce() + Send + 'static) {
    if let Err(e) = start_work(&SystemThreads, name, job, |()| {}) {
        tracing::warn!("{}", could_not_start(&e));
    }
}

/// Opens `path` with the program the system chooses for it.
fn open_path(path: PathBuf) {
    in_background("tools-open", move || start_opener(&path));
}

/// Starts the opener on `path`; the caller is a helper thread.
fn start_opener(path: &Path) {
    if let Err(e) = std::process::Command::new(opener()).arg(path).spawn() {
        tracing::warn!("could not open {}: {e}", path.display());
    }
}

/// Shows the folder of `path`, with the file selected where the system can do that.
fn show_in_folder(path: PathBuf) {
    in_background("tools-show", move || show_folder_now(&path));
}

/// Starts the file manager on `path`; the caller is a helper thread.
fn show_folder_now(path: &Path) {
    if cfg!(target_os = "windows") {
        let mut select = std::ffi::OsString::from("/select,");
        select.push(path);
        if let Err(e) = std::process::Command::new("explorer").arg(select).spawn() {
            tracing::warn!("could not show {}: {e}", path.display());
        }
    } else if let Some(dir) = path.parent() {
        start_opener(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// The command is rebuilt only when the settings changed. The first look (a page
    /// shown late, after the settings were already saved) always builds it.
    #[test]
    fn the_command_follows_a_settings_change_and_a_late_first_look_builds_it() {
        let mut last = None;
        let mut settings = crate::settings::CoordinatorSettings::default();
        assert!(settings_changed(&mut last, &settings), "late first look");
        assert!(!settings_changed(&mut last, &settings), "nothing changed");
        let before = headless_command(&settings).unwrap();
        settings.render_threads = settings.render_threads.wrapping_add(1);
        assert!(settings_changed(&mut last, &settings), "a settings change");
        assert!(!settings_changed(&mut last, &settings), "seen once");
        assert!(headless_command(&settings).is_ok());
        assert_ne!(before, "");
    }

    /// The render's file checks run on a helper thread. The check waits for a message
    /// the test sends after `start_work` returned, so a check run by the caller would hang.
    #[test]
    fn the_file_check_runs_after_the_handler_returned() {
        let dir = TempDir::new("tools-check");
        let form = RenderForm {
            scene: dir.join("missing.json").to_string_lossy().into_owned(),
            out: dir.join("out.png").to_string_lossy().into_owned(),
            width: "64".to_owned(),
            height: "64".to_owned(),
            samples: "4".to_owned(),
            ray: true,
            only_cpu: true,
        };
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let (answer_tx, answer) = std::sync::mpsc::channel::<Result<RenderArgs, String>>();
        start_work(
            &SystemThreads,
            "tools-check-test",
            move || {
                gate.recv().unwrap();
                render_args(&form)
            },
            move |checked| {
                answer_tx.send(checked).unwrap();
            },
        )
        .unwrap();
        assert!(answer.try_recv().is_err(), "the check ran on the caller");
        release.send(()).unwrap();
        let checked = answer
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        assert_eq!(
            checked.unwrap_err(),
            "The scene file cannot be found. Choose it again."
        );
    }

    /// A scene file that exists passes the file checks; the picture keeps the typed name and
    /// gains `.png` (the extension is added, never replaced).
    #[test]
    fn a_present_scene_file_passes_the_file_checks() {
        let dir = TempDir::new("tools-present");
        let scene = dir.join("scene.json");
        std::fs::write(&scene, "{}").unwrap();
        let form = RenderForm {
            scene: scene.to_string_lossy().into_owned(),
            out: dir.join("picture.jpg").to_string_lossy().into_owned(),
            width: "64".to_owned(),
            height: "64".to_owned(),
            samples: "4".to_owned(),
            ray: true,
            only_cpu: true,
        };
        let args = render_args(&form).unwrap();
        assert_eq!(args.out, dir.join("picture.jpg.png"));
        assert_eq!(args.compute_mode, ComputeMode::OnlyCpu);
    }

    /// A refused helper thread is an error the handler shows, not a hang.
    #[test]
    fn a_refused_background_thread_is_reported() {
        let refused = crate::blocks::thread_start::RefusingThreads::always();
        let started = start_work(&refused, "tools-open", || {}, |()| {});
        assert!(started.is_err());
    }

    /// A typed folder is no picture (this fails if a folder path is turned into a file), and a
    /// name with another extension only gains `.png`.
    #[test]
    fn a_typed_folder_is_refused_and_a_dotted_name_only_gains_png() {
        let dir = TempDir::new("tools-folder");
        let scene = dir.join("scene.json");
        std::fs::write(&scene, "{}").unwrap();
        let mut form = RenderForm {
            scene: scene.to_string_lossy().into_owned(),
            out: format!("{}/", dir.path().to_string_lossy()),
            width: "64".to_owned(),
            height: "64".to_owned(),
            samples: "4".to_owned(),
            ray: true,
            only_cpu: true,
        };
        assert_eq!(
            render_args(&form).unwrap_err(),
            "Type a file name for the picture, not a folder."
        );
        form.out = dir.join("shot.v2").to_string_lossy().into_owned();
        assert_eq!(render_args(&form).unwrap().out, dir.join("shot.v2.png"));
    }

    /// A picker answer that arrives while a render runs is refused, not applied.
    #[test]
    fn a_picker_answer_during_a_render_is_refused() {
        assert!(picker_refusal(true).is_some());
        assert!(picker_refusal(false).is_none());
    }
}
