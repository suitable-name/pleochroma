//! The one driver workaround of the GPU renderer.
//!
//! Mesa's RADV (the open AMD Vulkan driver) mis-schedules the megakernel. Zoned stones with
//! a domain structure (opal) or oriented inclusions then render wrong: GPU totals run about
//! 15 % high, and the all-features kernel yields NaN. The fault is in the shader compiler's
//! (ACO) instruction scheduler. `ACO_DEBUG=nosched` makes the shaders correct, while the
//! stock driver and `ACO_DEBUG=noopt` fail. The workaround stays on for every RADV driver
//! until a Mesa release with a fixed scheduler is confirmed.
//!
//! This module holds everything the desktop app and the headless worker share about it, and
//! none of it needs a GPU or the `gpu` feature:
//!
//! * [`RADV_ACO_DEBUG`], the ONE constant naming the compiler debug value that works around
//!   the fault. Change it here and everything else follows.
//! * [`GpuDriverIdentity`], what the wgpu adapter says about its driver, with the
//!   [`is_radv`](GpuDriverIdentity::is_radv) decision. `GpuContext::acquire_async` records it
//!   once per process ([`record_adapter`]) so the desktop app can learn the driver without
//!   touching wgpu itself ([`recorded_adapter`]).
//! * [`plan_environment`] computes the changes for a child process on Linux.
//!   [`WorkaroundPlan::prepare`] prepares an isolated Mesa shader cache or disables the cache
//!   if the folder cannot be created. [`PreparedWorkaround::configure_child`] puts the
//!   planned environment on a child command before it starts.
//! * [`apply`] is the unsafe boundary for applications that initialize Vulkan in the
//!   current process. [`restart_env_edits`] restores the environment for their restarted child.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

/// The environment variable of Mesa's AMD shader compiler (ACO) that carries debug options.
pub const ACO_DEBUG_ENV: &str = "ACO_DEBUG";

/// The environment variable that moves Mesa's on-disk shader cache.
pub const SHADER_CACHE_DIR_ENV: &str = "MESA_SHADER_CACHE_DIR";

/// The environment variable that switches Mesa's on-disk shader cache off.
pub const SHADER_CACHE_DISABLE_ENV: &str = "MESA_SHADER_CACHE_DISABLE";

/// The `ACO_DEBUG` value that works around the RADV scheduler fault: it turns off ACO's
/// instruction scheduler. THE one place this value is written down.
pub const RADV_ACO_DEBUG: &str = "nosched";

/// The folder (inside an app's cache folder) holding the Mesa shader cache of a run with the
/// workaround, named after [`RADV_ACO_DEBUG`] so a different workaround value never shares a
/// cache with this one.
#[must_use]
pub fn shader_cache_folder() -> String {
    format!("mesa-shader-cache-{RADV_ACO_DEBUG}")
}

/// The name of the app's own GPU pipeline-cache folder.
///
/// `pipeline_cache`, or `pipeline_cache-<value>` while the workaround is in force, so that
/// stock and workaround runs never share cached pipelines.
#[must_use]
pub fn pipeline_cache_folder(workaround_active: bool) -> String {
    if workaround_active {
        format!("pipeline_cache-{RADV_ACO_DEBUG}")
    } else {
        "pipeline_cache".to_owned()
    }
}

/// The path from a per-user folder variable, when it is absolute and nonempty.
///
/// The XDG rules treat empty and relative values as unset. Apply the same rule to
/// `HOME`, `APPDATA` and `LOCALAPPDATA`.
#[must_use]
pub fn user_folder(value: Option<OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

/// The per-user cache folder of the platform: `%LOCALAPPDATA%`, `~/Library/Caches`,
/// `$XDG_CACHE_HOME` or `~/.cache`. `None` when none of those variables names an absolute folder.
#[must_use]
pub fn platform_cache_dir() -> Option<PathBuf> {
    cache_dir_from(
        std::env::consts::OS,
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("XDG_CACHE_HOME"),
        std::env::var_os("HOME"),
    )
}

/// [`platform_cache_dir`] of the system `os` (as [`std::env::consts::OS`] names it).
fn cache_dir_from(
    os: &str,
    local_app_data: Option<OsString>,
    xdg_cache_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    match os {
        "windows" => user_folder(local_app_data),
        "macos" => user_folder(home).map(|home| home.join("Library").join("Caches")),
        _ => user_folder(xdg_cache_home)
            .or_else(|| user_folder(home).map(|home| home.join(".cache"))),
    }
}

/// AMD's PCI vendor id, as the kernel's DRM sysfs `vendor` files spell it.
const AMD_PCI_VENDOR: &str = "0x1002";

/// Whether the `(PCI vendor, kernel driver)` pairs of a machine's DRM devices include an AMD GPU
/// on the `amdgpu` kernel driver: the only GPUs Mesa's RADV runs on.
#[must_use]
pub fn amdgpu_among<'a>(devices: impl IntoIterator<Item = (&'a str, Option<&'a str>)>) -> bool {
    devices.into_iter().any(|(vendor, driver)| {
        vendor.trim().eq_ignore_ascii_case(AMD_PCI_VENDOR) && driver == Some("amdgpu")
    })
}

/// Whether this machine has a GPU Mesa's RADV can drive.
///
/// Some `/sys/class/drm/card<N>` device has AMD's PCI vendor id and the `amdgpu` kernel driver.
/// Reads sysfs only, so it can decide the headless worker's default before the GPU is touched.
/// Always `false` off Linux.
///
/// A machine with an AMD GPU next to another one (an AMD iGPU beside an NVIDIA card) counts:
/// which adapter wgpu picks is only known after Vulkan starts, and another vendor's driver
/// ignores the Mesa variables.
#[must_use]
pub fn amd_gpu_present() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return false;
    };
    let devices: Vec<(String, Option<String>)> = entries
        .flatten()
        // `card0` is a GPU; `card0-DP-1` is one of its connectors.
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("card") && !name.contains('-'))
        })
        .map(|entry| {
            let device = entry.path().join("device");
            let vendor = std::fs::read_to_string(device.join("vendor")).unwrap_or_default();
            let driver = std::fs::read_link(device.join("driver"))
                .ok()
                .and_then(|link| link.file_name()?.to_str().map(str::to_owned));
            (vendor, driver)
        })
        .collect();
    amdgpu_among(
        devices
            .iter()
            .map(|(vendor, driver)| (vendor.as_str(), driver.as_deref())),
    )
}

/// Whether the debug-option string `value` of `ACO_DEBUG` (options separated by commas,
/// spaces, semicolons or colons) contains the option `flag`.
#[must_use]
pub fn aco_debug_has(value: &str, flag: &str) -> bool {
    value
        .split([',', ' ', ';', ':', '\t'])
        .any(|option| option == flag)
}

/// Whether the workaround is in force in THIS process right now: `ACO_DEBUG` (set by
/// [`apply`] or by the user) names [`RADV_ACO_DEBUG`]. Only meaningful on Linux.
#[must_use]
pub fn workaround_active() -> bool {
    std::env::var_os(ACO_DEBUG_ENV)
        .is_some_and(|value| aco_debug_has(&value.to_string_lossy(), RADV_ACO_DEBUG))
}

// --- The adapter ---------------------------------------------------------------------------

/// What the wgpu adapter reports about its driver: the three strings of `wgpu::AdapterInfo`
/// that identify it, copied so no wgpu type leaks into the callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuDriverIdentity {
    /// The adapter name (`AMD Radeon 780M Graphics (RADV PHOENIX)`).
    pub name: String,
    /// The driver name (`radv` for Mesa's RADV).
    pub driver: String,
    /// The driver's version text (`Mesa 26.2.5`, optionally followed by ` (git-...)`).
    pub driver_info: String,
}

impl GpuDriverIdentity {
    /// Whether this is Mesa's RADV driver: the driver name is `radv`, or the adapter name
    /// carries `RADV` (RADV puts it in the device name).
    #[must_use]
    pub fn is_radv(&self) -> bool {
        self.driver.trim().eq_ignore_ascii_case("radv")
            || self.name.to_ascii_uppercase().contains("RADV")
    }

    /// The driver version as the driver spells it, without a trailing ` (git-...)` build
    /// note: `Mesa 26.2.5`. Empty when the driver gave no version text.
    #[must_use]
    pub fn version_label(&self) -> String {
        let info = self.driver_info.trim();
        info.split_once(" (")
            .map_or(info, |(version, _)| version)
            .trim()
            .to_owned()
    }

    /// The driver in one phrase for a message: `Mesa 26.2.5 (RADV)`, or `Mesa RADV (version
    /// unknown)` when the driver gave no version text.
    #[must_use]
    pub fn describe(&self) -> String {
        let version = self.version_label();
        if version.is_empty() {
            "Mesa RADV (version unknown)".to_owned()
        } else {
            format!("{version} (RADV)")
        }
    }
}

/// The first adapter observed; later observations are ignored.
struct AdapterRecord(OnceLock<GpuDriverIdentity>);

impl AdapterRecord {
    const fn new() -> Self {
        Self(OnceLock::new())
    }

    fn record(&self, name: &str, driver: &str, driver_info: &str) {
        let _ = self.0.set(GpuDriverIdentity {
            name: name.to_owned(),
            driver: driver.to_owned(),
            driver_info: driver_info.to_owned(),
        });
    }

    fn first(&self) -> Option<&GpuDriverIdentity> {
        self.0.get()
    }
}

static ADAPTER: AdapterRecord = AdapterRecord::new();

/// Records the adapter this process acquired (the first one wins; later calls are ignored).
/// Called by `GpuContext::acquire_async` right after `request_adapter`.
pub fn record_adapter(name: &str, driver: &str, driver_info: &str) {
    ADAPTER.record(name, driver, driver_info);
}

/// The adapter [`record_adapter`] recorded, or `None` while no GPU was acquired (or in a
/// build without the `gpu` feature, which never acquires one).
#[must_use]
pub fn recorded_adapter() -> Option<&'static GpuDriverIdentity> {
    ADAPTER.first()
}

// --- The start-up step ---------------------------------------------------------------------

/// Where Mesa's shader cache goes while the workaround is in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShaderCache {
    /// A folder of its own (`MESA_SHADER_CACHE_DIR`).
    Folder(PathBuf),
    /// No usable folder: the cache is switched off (`MESA_SHADER_CACHE_DISABLE=true`), which
    /// is slower but never serves a shader compiled without the workaround.
    Disabled,
}

/// The outcome of [`apply`], or a projection when returned by [`plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkaroundStatus {
    /// Nobody asked for the workaround (the setting is off or not yet answered).
    NotRequested,
    /// Not a Linux build: RADV exists only there.
    UnsupportedPlatform,
    /// The user set `ACO_DEBUG` themselves; their value stays. When it names the workaround
    /// ([`RADV_ACO_DEBUG`]) the Mesa shader cache moves exactly as for [`Self::Applied`], and
    /// the second field says where; any other value changes nothing else (the field is `None`).
    UserAcoDebug(String, Option<ShaderCache>),
    /// The workaround is in force: `ACO_DEBUG` is [`RADV_ACO_DEBUG`] and the cache moved.
    Applied(ShaderCache),
}

impl WorkaroundStatus {
    /// Whether this process runs with the workaround ([`Self::Applied`], or a user value
    /// that already contains it).
    #[must_use]
    pub fn is_active(&self) -> bool {
        match self {
            Self::Applied(_) => true,
            Self::UserAcoDebug(value, _) => aco_debug_has(value, RADV_ACO_DEBUG),
            Self::NotRequested | Self::UnsupportedPlatform => false,
        }
    }

    /// One log line saying what happened.
    #[must_use]
    pub fn log_line(&self) -> String {
        match self {
            Self::NotRequested => "RADV scheduler workaround: not requested".to_owned(),
            Self::UnsupportedPlatform => {
                "RADV scheduler workaround: not applicable on this platform".to_owned()
            }
            Self::UserAcoDebug(value, None) => format!(
                "RADV scheduler workaround: {ACO_DEBUG_ENV}={value} was set by the user and is left alone"
            ),
            Self::UserAcoDebug(value, Some(ShaderCache::Folder(dir))) => format!(
                "RADV scheduler workaround on: {ACO_DEBUG_ENV}={value} was set by the user, {SHADER_CACHE_DIR_ENV}={}",
                dir.display()
            ),
            Self::UserAcoDebug(value, Some(ShaderCache::Disabled)) => format!(
                "RADV scheduler workaround on: {ACO_DEBUG_ENV}={value} was set by the user, Mesa shader cache disabled (no cache folder)"
            ),
            Self::Applied(ShaderCache::Folder(dir)) => format!(
                "RADV scheduler workaround on: {ACO_DEBUG_ENV}={RADV_ACO_DEBUG}, {SHADER_CACHE_DIR_ENV}={}",
                dir.display()
            ),
            Self::Applied(ShaderCache::Disabled) => format!(
                "RADV scheduler workaround on: {ACO_DEBUG_ENV}={RADV_ACO_DEBUG}, Mesa shader cache disabled (no cache folder)"
            ),
        }
    }
}

/// Previews the startup outcome without reading or changing the environment or filesystem.
///
/// The returned status describes what startup would do if the cache folder is usable.
/// Use [`plan_environment`] to obtain environment edits for a child process.
///
/// * `requested`: the stored setting says `on` (or the worker was told so).
/// * `linux`: whether this is a Linux build.
/// * `user_aco_debug`: the current value of `ACO_DEBUG`; an empty value counts as unset.
/// * `cache_root`: the app's own cache folder (`<cache>/pleochroma-cut`), or `None`.
#[must_use]
pub fn plan(
    requested: bool,
    linux: bool,
    user_aco_debug: Option<&OsStr>,
    cache_root: Option<&Path>,
) -> WorkaroundStatus {
    if !requested {
        return WorkaroundStatus::NotRequested;
    }
    if !linux {
        return WorkaroundStatus::UnsupportedPlatform;
    }
    let cache = || {
        cache_root.map_or(ShaderCache::Disabled, |root| {
            ShaderCache::Folder(root.join(shader_cache_folder()))
        })
    };
    if let Some(value) = user_aco_debug.filter(|value| !value.is_empty()) {
        let value = value.to_string_lossy().into_owned();
        // The workaround only works with a cache of its own, whoever set the value.
        let cache = aco_debug_has(&value, RADV_ACO_DEBUG).then(cache);
        return WorkaroundStatus::UserAcoDebug(value, cache);
    }
    WorkaroundStatus::Applied(cache())
}

/// The three Mesa variables in the child's intended environment before the workaround.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DriverEnvironment {
    /// The original `ACO_DEBUG` value.
    pub aco_debug: Option<OsString>,
    /// The original `MESA_SHADER_CACHE_DIR` value.
    pub cache_dir: Option<OsString>,
    /// The original `MESA_SHADER_CACHE_DISABLE` value.
    pub cache_disable: Option<OsString>,
}

impl DriverEnvironment {
    /// Reads the current process's values for a child that would inherit them.
    #[must_use]
    pub fn inherited() -> Self {
        Self {
            aco_debug: std::env::var_os(ACO_DEBUG_ENV),
            cache_dir: std::env::var_os(SHADER_CACHE_DIR_ENV),
            cache_disable: std::env::var_os(SHADER_CACHE_DISABLE_ENV),
        }
    }
}

/// A proposed workaround computed from the intended environment and cache root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkaroundPlan {
    original: DriverEnvironment,
    status: WorkaroundStatus,
}

/// Plans edits relative to the child's intended environment. This only uses its inputs.
///
/// ```no_run
/// use pleochroma::renderer::gpu_driver::{DriverEnvironment, plan_environment};
/// use std::{path::Path, process::Command};
///
/// let environment = DriverEnvironment::inherited();
/// let prepared = plan_environment(
///     true,
///     cfg!(target_os = "linux"),
///     &environment,
///     Some(Path::new("/path/to/app/cache")),)
/// .prepare();
/// let mut renderer = Command::new("renderer");
/// prepared.configure_child(&mut renderer);
/// let _status = renderer.status()?;
/// # Ok::<(), std::io::Error>(())
/// ```
#[must_use]
pub fn plan_environment(
    requested: bool,
    linux: bool,
    original: &DriverEnvironment,
    cache_root: Option<&Path>,
) -> WorkaroundPlan {
    WorkaroundPlan {
        status: plan(requested, linux, original.aco_debug.as_deref(), cache_root),
        original: original.clone(),
    }
}

/// A variable and the value a child should receive. `None` removes the variable.
pub type EnvironmentEdit = (&'static str, Option<OsString>);

/// The environment changes for starting a renderer and undoing them on restart.
#[derive(Debug)]
pub struct PreparedWorkaround {
    original: DriverEnvironment,
    additions: Vec<(&'static str, OsString)>,
    restart: Vec<EnvironmentEdit>,
    status: WorkaroundStatus,
}

impl WorkaroundPlan {
    /// Prepares the isolated cache, then computes the edits from the actual cache outcome.
    /// When cache creation fails, the edits disable Mesa's cache to avoid stale shaders.
    #[must_use]
    pub fn prepare(mut self) -> PreparedWorkaround {
        let mut additions = Vec::new();
        let mut restart = Vec::new();
        if matches!(self.status, WorkaroundStatus::Applied(_)) {
            additions.push((ACO_DEBUG_ENV, OsString::from(RADV_ACO_DEBUG)));
            restart.push((ACO_DEBUG_ENV, self.original.aco_debug.clone()));
        }
        let cache = match &mut self.status {
            WorkaroundStatus::Applied(cache) | WorkaroundStatus::UserAcoDebug(_, Some(cache)) => {
                Some(cache)
            }
            _ => None,
        };
        if let Some(cache) = cache {
            if let ShaderCache::Folder(dir) = cache {
                // A child can start in a different working directory.
                let folder = std::path::absolute(&*dir).and_then(|path| {
                    std::fs::create_dir_all(&path)?;
                    Ok(path)
                });
                match folder {
                    Ok(path) => *dir = path,
                    Err(error) => {
                        eprintln!(
                            "pleochroma: could not create the Mesa shader cache folder {} ({error}). \
                             The Mesa shader cache is switched off instead.",
                            dir.display()
                        );
                        *cache = ShaderCache::Disabled;
                    }
                }
            }
            match cache {
                ShaderCache::Folder(dir) => {
                    additions.push((SHADER_CACHE_DIR_ENV, dir.as_os_str().to_owned()));
                    restart.push((SHADER_CACHE_DIR_ENV, self.original.cache_dir.clone()));
                }
                ShaderCache::Disabled => {
                    additions.push((SHADER_CACHE_DISABLE_ENV, OsString::from("true")));
                    restart.push((
                        SHADER_CACHE_DISABLE_ENV,
                        self.original.cache_disable.clone(),
                    ));
                }
            }
        }
        PreparedWorkaround {
            original: self.original,
            additions,
            restart,
            status: self.status,
        }
    }
}

impl PreparedWorkaround {
    /// The outcome the prepared edits give a child when it starts with those edits.
    #[must_use]
    pub const fn status(&self) -> &WorkaroundStatus {
        &self.status
    }

    /// Variables to set in a child that already has the intended starting environment.
    #[must_use]
    pub fn env_edits(&self) -> &[(&'static str, OsString)] {
        &self.additions
    }

    /// The edits needed to undo the overrides in a command that would inherit them.
    #[must_use]
    pub fn restart_env_edits(&self) -> &[EnvironmentEdit] {
        &self.restart
    }

    /// Sets the three Mesa variables on a child command using the intended starting environment
    /// and the prepared overrides. Other command variables are left alone.
    pub fn configure_child(&self, command: &mut Command) {
        for (key, original) in [
            (ACO_DEBUG_ENV, &self.original.aco_debug),
            (SHADER_CACHE_DIR_ENV, &self.original.cache_dir),
            (SHADER_CACHE_DISABLE_ENV, &self.original.cache_disable),
        ] {
            if let Some(value) = original {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
        command.envs(self.additions.iter().map(|(key, value)| (*key, value)));
    }
}

#[derive(Default)]
struct StartupApplication {
    restoration: OnceLock<Vec<EnvironmentEdit>>,
    status: OnceLock<WorkaroundStatus>,
}

impl StartupApplication {
    fn completed(&self) -> Option<WorkaroundStatus> {
        let status = self.status.get().cloned();
        assert!(
            status.is_some() || self.restoration.get().is_none(),
            "a previous RADV startup application did not finish"
        );
        status
    }

    fn install(
        &self,
        prepared: PreparedWorkaround,
        mut set: impl FnMut(&'static str, &OsStr),
    ) -> WorkaroundStatus {
        if let Some(status) = self.completed() {
            return status;
        }
        if prepared.additions.is_empty() {
            return prepared.status;
        }
        // Claim the startup operation and retain its original environment before the first write.
        // The claim survives an interrupted installation, so partial changes cannot be retried.
        assert!(
            self.restoration.set(prepared.restart).is_ok(),
            "another RADV startup application owns the environment"
        );
        for (key, value) in &prepared.additions {
            set(key, value);
        }
        self.status.get_or_init(|| prepared.status).clone()
    }
}

static STARTUP: StartupApplication = StartupApplication {
    restoration: OnceLock::new(),
    status: OnceLock::new(),
};

/// Applies the workaround to the current process at startup.
///
/// After the first call that changes variables, later calls return its outcome. When startup
/// was interrupted after claiming the environment, later calls panic. Use [`plan_environment`]
/// and [`PreparedWorkaround::configure_child`] to configure a separate renderer safely.
///
/// # Safety
///
/// The caller must guarantee exclusive process-wide access to the environment for the entire
/// call, including against reads and writes in native code on any other thread. A Linux
/// application can call this during single-threaded startup. A library lock cannot provide
/// this guarantee. Call before initializing Vulkan or wgpu so Mesa reads the new values.
///
/// ```compile_fail,E0133
/// use pleochroma::renderer::gpu_driver::apply;
///
/// let _status = apply(true, None);
/// ```
///
/// ```
/// use pleochroma::renderer::gpu_driver::{WorkaroundStatus, apply};
/// use std::path::Path;
///
/// let _startup: unsafe fn(bool, Option<&Path>) -> WorkaroundStatus = apply;
/// ```
#[must_use]
pub unsafe fn apply(requested: bool, cache_root: Option<&Path>) -> WorkaroundStatus {
    if let Some(status) = STARTUP.completed() {
        return status;
    }
    let prepared = plan_environment(
        requested,
        cfg!(target_os = "linux"),
        &DriverEnvironment::inherited(),
        cache_root,
    )
    .prepare();
    STARTUP.install(prepared, |key, value| {
        // SAFETY: the caller guarantees exclusive process-wide environment access.
        unsafe { std::env::set_var(key, value) };
    })
}

/// The edits that restore the environment from before [`apply`] in a restarted child.
/// A value of `None` removes a variable the workaround originally added.
#[must_use]
pub fn restart_env_edits() -> Vec<EnvironmentEdit> {
    STARTUP.restoration.get().cloned().unwrap_or_default()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod env_tests;

#[cfg(test)]
mod tests;
