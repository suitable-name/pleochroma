use super::*;

fn identity(name: &str, driver: &str, info: &str) -> GpuDriverIdentity {
    GpuDriverIdentity {
        name: name.to_owned(),
        driver: driver.to_owned(),
        driver_info: info.to_owned(),
    }
}

#[test]
fn radv_is_recognised_by_driver_name_or_device_name() {
    assert!(
        identity(
            "AMD Radeon 780M Graphics (RADV PHOENIX)",
            "radv",
            "Mesa 26.2.5"
        )
        .is_radv()
    );
    assert!(identity("anything", "RADV", "").is_radv(), "any case");
    assert!(identity("AMD Radeon (RADV GFX1103_R1)", "", "").is_radv());
    assert!(!identity("NVIDIA GeForce RTX 4090", "NVIDIA", "550.54").is_radv());
    assert!(!identity("AMD Radeon RX 7900", "AMD proprietary driver", "2.0.300").is_radv());
    assert!(
        !identity(
            "Intel(R) Graphics (ADL GT2)",
            "Intel open-source Mesa driver",
            "Mesa 26.2.5"
        )
        .is_radv()
    );
    assert!(!identity("", "", "").is_radv());
}

#[test]
fn the_version_text_loses_a_trailing_git_note() {
    let radv = |info: &str| identity("x (RADV Y)", "radv", info);
    assert_eq!(radv("Mesa 26.2.5").version_label(), "Mesa 26.2.5");
    assert_eq!(
        radv("Mesa 26.2.5 (git-1a2b3c)").version_label(),
        "Mesa 26.2.5"
    );
    assert_eq!(radv("  Mesa 26.2.5  ").version_label(), "Mesa 26.2.5");
    assert_eq!(radv("").version_label(), "");
    assert_eq!(radv("Mesa 26.2.5").describe(), "Mesa 26.2.5 (RADV)");
    assert_eq!(radv("").describe(), "Mesa RADV (version unknown)");
}

#[test]
fn the_workaround_value_is_one_constant_everything_follows() {
    assert!(shader_cache_folder().ends_with(RADV_ACO_DEBUG));
    assert!(pipeline_cache_folder(true).ends_with(RADV_ACO_DEBUG));
    assert_eq!(pipeline_cache_folder(false), "pipeline_cache");
    assert_ne!(pipeline_cache_folder(true), pipeline_cache_folder(false));
}

#[test]
fn only_an_amd_gpu_on_the_amdgpu_kernel_driver_counts() {
    assert!(amdgpu_among([("0x1002\n", Some("amdgpu"))]));
    assert!(amdgpu_among([
        ("0x10de\n", Some("nvidia")),
        ("0x1002\n", Some("amdgpu"))
    ]));
    assert!(!amdgpu_among([("0x10de\n", Some("nvidia"))]));
    assert!(!amdgpu_among([("0x8086\n", Some("i915"))]));
    // The `radeon` kernel driver, or no driver bound: RADV does not run there.
    assert!(!amdgpu_among([("0x1002\n", Some("radeon"))]));
    assert!(!amdgpu_among([("0x1002\n", None)]));
    assert!(!amdgpu_among(std::iter::empty()));
}

#[test]
fn aco_debug_options_are_found_among_separators() {
    assert!(aco_debug_has("nosched", "nosched"));
    assert!(aco_debug_has("validateir,nosched", "nosched"));
    assert!(aco_debug_has("validateir nosched", "nosched"));
    assert!(aco_debug_has("a:nosched;b", "nosched"));
    assert!(!aco_debug_has("noschedx", "nosched"));
    assert!(!aco_debug_has("noopt", "nosched"));
    assert!(!aco_debug_has("", "nosched"));
}

#[test]
fn nothing_is_done_unless_requested_on_linux() {
    let root = Path::new("/home/u/.cache/pleochroma-cut");
    assert_eq!(
        plan(false, true, None, Some(root)),
        WorkaroundStatus::NotRequested
    );
    assert_eq!(
        plan(true, false, None, Some(root)),
        WorkaroundStatus::UnsupportedPlatform
    );
}

#[test]
fn a_requested_workaround_sets_the_constant_and_a_cache_folder_of_its_own() {
    let root = Path::new("/home/u/.cache/pleochroma-cut");
    let status = plan(true, true, None, Some(root));
    assert_eq!(
        status,
        WorkaroundStatus::Applied(ShaderCache::Folder(root.join(shader_cache_folder())))
    );
    assert!(status.is_active());
    // An empty ACO_DEBUG is not the user's own.
    assert_eq!(plan(true, true, Some(OsStr::new("")), Some(root)), status);
    assert!(status.log_line().contains("nosched"));
}

#[test]
fn without_a_cache_root_the_mesa_cache_is_switched_off() {
    let status = plan(true, true, None, None);
    assert_eq!(status, WorkaroundStatus::Applied(ShaderCache::Disabled));
    assert!(status.is_active());
    assert!(status.log_line().contains("cache disabled"));
}

#[test]
fn a_value_the_user_set_is_respected_and_nothing_else_is_touched() {
    let root = Path::new("/home/u/.cache/pleochroma-cut");
    let status = plan(true, true, Some(OsStr::new("noopt")), Some(root));
    assert_eq!(
        status,
        WorkaroundStatus::UserAcoDebug("noopt".to_owned(), None)
    );
    assert!(!status.is_active(), "noopt is not the workaround");
    assert!(status.log_line().contains("left alone"));
}

/// A user-set `ACO_DEBUG` that names `nosched` gets the redirected Mesa cache
/// folder too, so the driver cannot serve shaders compiled without the workaround.
#[test]
fn a_user_value_naming_the_workaround_gets_the_cache_folder_of_its_own() {
    let root = Path::new("/home/u/.cache/pleochroma-cut");
    for value in ["nosched", "validateir,nosched"] {
        let own = plan(true, true, Some(OsStr::new(value)), Some(root));
        assert_eq!(
            own,
            WorkaroundStatus::UserAcoDebug(
                value.to_owned(),
                Some(ShaderCache::Folder(root.join(shader_cache_folder())))
            )
        );
        assert!(own.is_active(), "the user already runs the workaround");
        assert!(own.log_line().contains(SHADER_CACHE_DIR_ENV));
    }
    let without_root = plan(true, true, Some(OsStr::new("nosched")), None);
    assert_eq!(
        without_root,
        WorkaroundStatus::UserAcoDebug("nosched".to_owned(), Some(ShaderCache::Disabled))
    );
    assert!(without_root.log_line().contains("cache disabled"));
    // A value that only looks like the workaround does not move the cache.
    assert_eq!(
        plan(true, true, Some(OsStr::new("noschedx")), Some(root)),
        WorkaroundStatus::UserAcoDebug("noschedx".to_owned(), None)
    );
}

#[test]
fn an_empty_or_relative_folder_variable_counts_as_unset() {
    let abs = std::path::absolute(std::env::temp_dir()).expect("absolute temp directory");
    assert_eq!(user_folder(None), None);
    assert_eq!(user_folder(Some(OsString::new())), None);
    assert_eq!(user_folder(Some("relative".into())), None);
    assert_eq!(user_folder(Some(abs.clone().into_os_string())), Some(abs.clone()));

    let absolute = || Some(abs.clone().into_os_string());
    let empty = || Some(OsString::new());
    let relative = || Some("relative".into());
    let windows = |local, xdg, home| cache_dir_from("windows", local, xdg, home);
    assert_eq!(windows(absolute(), None, None), Some(abs.clone()));
    assert_eq!(windows(empty(), None, absolute()), None);
    assert_eq!(windows(relative(), absolute(), absolute()), None);

    let mac = |local, xdg, home| cache_dir_from("macos", local, xdg, home);
    assert_eq!(mac(None, None, absolute()), Some(abs.join("Library/Caches")));
    assert_eq!(mac(absolute(), absolute(), empty()), None);
    assert_eq!(mac(None, None, relative()), None);

    let linux = |local, xdg, home| cache_dir_from("linux", local, xdg, home);
    assert_eq!(linux(None, absolute(), None), Some(abs.clone()));
    assert_eq!(linux(None, empty(), absolute()), Some(abs.join(".cache")));
    assert_eq!(linux(None, relative(), absolute()), Some(abs.join(".cache")));
    assert_eq!(linux(None, None, empty()), None);
    assert_eq!(linux(None, None, relative()), None);
}
