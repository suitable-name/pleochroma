//! The one-shot `render` subcommand.

#[cfg(feature = "worker")]
use crate::cli::{Command, ComputeMode, RenderArgs};
use crate::cli::{EngineChoice, parse};
#[cfg(feature = "worker")]
use std::path::PathBuf;

#[cfg(feature = "worker")]
#[test]
fn parses_a_well_formed_render_command() {
    let argv = [
        "render",
        "--scene",
        "scene.json",
        "--out",
        "out.png",
        "--width",
        "3840",
        "--height",
        "2160",
        "--samples",
        "4096",
        "--threads",
        "8",
    ]
    .map(String::from);
    let cmd = parse(&argv).unwrap();
    assert_eq!(
        cmd,
        Command::Render(RenderArgs {
            engine: None,
            scene: PathBuf::from("scene.json"),
            out: PathBuf::from("out.png"),
            width: 3840,
            height: 2160,
            samples: 4096,
            threads: 8,
            compute_mode: ComputeMode::Hybrid,
        })
    );
}

#[cfg(feature = "worker")]
#[test]
fn render_threads_defaults_to_zero_meaning_auto() {
    let argv = [
        "render",
        "--scene",
        "s.json",
        "--out",
        "o.png",
        "--width",
        "8",
        "--height",
        "8",
        "--samples",
        "4",
    ]
    .map(String::from);
    let Command::Render(parsed) = parse(&argv).unwrap() else {
        panic!("expected Render")
    };
    assert_eq!(parsed.threads, 0);
}

/// Base argv for `render`'s required flags, shared by the `--only-*`/`compute_mode` tests.
fn render_argv_base() -> Vec<String> {
    [
        "render",
        "--scene",
        "s.json",
        "--out",
        "o.png",
        "--width",
        "8",
        "--height",
        "8",
        "--samples",
        "4",
    ]
    .map(String::from)
    .to_vec()
}

#[cfg(feature = "worker")]
#[test]
fn render_compute_mode_defaults_to_hybrid_when_neither_only_flag_is_given() {
    let Command::Render(args) = parse(&render_argv_base()).unwrap() else {
        panic!("expected Render")
    };
    assert_eq!(args.compute_mode, ComputeMode::Hybrid);
}

#[cfg(feature = "worker")]
#[test]
fn render_only_cpu_flag_parses_to_only_cpu() {
    let mut argv = render_argv_base();
    argv.push("--only-cpu".to_string());
    let Command::Render(parsed) = parse(&argv).unwrap() else {
        panic!("expected Render")
    };
    assert_eq!(parsed.compute_mode, ComputeMode::OnlyCpu);
}

#[cfg(feature = "gpu")]
#[test]
fn render_only_gpu_flag_parses_to_only_gpu_on_a_gpu_build() {
    let mut argv = render_argv_base();
    argv.push("--only-gpu".to_string());
    let Command::Render(parsed) = parse(&argv).unwrap() else {
        panic!("expected Render")
    };
    assert_eq!(parsed.compute_mode, ComputeMode::OnlyGpu);
}

/// Without the `gpu` feature there's no GPU path to satisfy `--only-gpu`, so it must
/// error rather than silently behave like `--only-cpu` or `Hybrid`.
#[cfg(not(feature = "gpu"))]
#[test]
fn render_only_gpu_flag_is_rejected_without_the_gpu_feature() {
    let mut argv = render_argv_base();
    argv.push("--only-gpu".to_string());
    let err = parse(&argv).unwrap_err();
    assert!(err.contains("--only-gpu"), "{err}");
    assert!(err.contains("gpu"), "{err}");
}

/// Passing both flags is a parse error, not silent last-wins, regardless of build.
#[test]
fn render_only_gpu_and_only_cpu_together_is_a_parse_error() {
    let mut argv = render_argv_base();
    argv.push("--only-gpu".to_string());
    argv.push("--only-cpu".to_string());
    let err = parse(&argv).unwrap_err();
    assert!(err.contains("mutually exclusive"), "{err}");

    // Order must not matter.
    let mut argv = render_argv_base();
    argv.push("--only-cpu".to_string());
    argv.push("--only-gpu".to_string());
    assert!(parse(&argv).is_err());
}

/// Repeating the same flag is not a conflict -- only two different `--only-*` flags are.
#[cfg(feature = "worker")]
#[test]
fn render_repeating_the_same_only_flag_is_not_an_error() {
    let mut argv = render_argv_base();
    argv.push("--only-cpu".to_string());
    argv.push("--only-cpu".to_string());
    let Command::Render(parsed) = parse(&argv).unwrap() else {
        panic!("expected Render")
    };
    assert_eq!(parsed.compute_mode, ComputeMode::OnlyCpu);
}

#[test]
fn render_rejects_missing_required_flags() {
    let argv = ["render", "--scene", "s.json"].map(String::from);
    assert!(parse(&argv).is_err());
}

#[test]
fn render_rejects_a_negative_width_at_the_parse_layer() {
    let argv = [
        "render",
        "--scene",
        "s.json",
        "--out",
        "o.png",
        "--width",
        "-100",
        "--height",
        "8",
        "--samples",
        "4",
    ]
    .map(String::from);
    assert!(parse(&argv).is_err());
}

#[test]
fn render_rejects_a_non_numeric_samples_value() {
    let argv = [
        "render",
        "--scene",
        "s.json",
        "--out",
        "o.png",
        "--width",
        "8",
        "--height",
        "8",
        "--samples",
        "lots",
    ]
    .map(String::from);
    assert!(parse(&argv).is_err());
}

/// The picture is always a PNG, so an `--out` name with another extension is refused
/// when the line is parsed; `.png` in any case and a name without an extension are fine.
#[cfg(feature = "worker")]
#[test]
fn render_out_with_an_extension_other_than_png_is_refused_at_parse_time() {
    for name in [
        "picture.jpg",
        "picture.jpeg",
        "render.bmp",
        "dir.d/render.tiff",
    ] {
        let mut argv = render_argv_base();
        let at = argv.iter().position(|a| a == "o.png").unwrap();
        argv[at] = name.to_owned();
        let err = parse(&argv).unwrap_err();
        assert!(err.contains("--out"), "{name}: {err}");
        assert!(err.contains(".png"), "{name}: {err}");
    }
    for name in [
        "picture.png",
        "PICTURE.PNG",
        "Render.Png",
        "result",
        "dir.d/result",
    ] {
        let mut argv = render_argv_base();
        let at = argv.iter().position(|a| a == "o.png").unwrap();
        argv[at] = name.to_owned();
        let Command::Render(parsed) = parse(&argv).unwrap_or_else(|e| panic!("{name}: {e}")) else {
            panic!("expected Render")
        };
        assert_eq!(parsed.out, PathBuf::from(name));
    }
}

/// The same rule, as the function the window's Tools page reaches through `render_cmd::run`.
#[test]
fn check_render_out_is_the_one_rule_for_the_output_name() {
    use crate::cli::check_render_out;
    use std::path::Path;
    assert!(check_render_out(Path::new("a.png")).is_ok());
    assert!(check_render_out(Path::new("a")).is_ok());
    assert!(check_render_out(Path::new("a.jpg")).is_err());
}

#[cfg(feature = "worker")]
#[test]
fn engine_override_is_validated_without_loading_the_renderer() {
    let base = [
        "render",
        "--scene",
        "s.json",
        "--out",
        "o.png",
        "--width",
        "16",
        "--height",
        "16",
        "--samples",
        "4",
    ];
    for (name, expected) in [("path", EngineChoice::Path), ("ray", EngineChoice::Ray)] {
        let mut argv: Vec<String> = base.iter().map(|s| (*s).to_owned()).collect();
        argv.extend(["--engine".to_owned(), name.to_owned()]);
        let Command::Render(parsed) = parse(&argv).unwrap() else {
            panic!("render command");
        };
        assert_eq!(parsed.engine, Some(expected));
    }
    let mut argv: Vec<String> = base.iter().map(|s| (*s).to_owned()).collect();
    argv.extend(["--engine".to_owned(), "unknown".to_owned()]);
    assert!(parse(&argv).is_err());
}

/// The engine is one type, made in one place: `EngineChoice::from_flag` is the only
/// spelling check, and a third spelling is refused with the one message.
#[test]
fn the_engine_flag_is_read_into_a_two_variant_type_in_one_place() {
    assert_eq!(EngineChoice::from_flag("path"), Ok(EngineChoice::Path));
    assert_eq!(EngineChoice::from_flag("ray"), Ok(EngineChoice::Ray));
    for other in ["", "Path", "Ray", "rays"] {
        assert_eq!(
            EngineChoice::from_flag(other),
            Err("--engine must be path or ray".to_owned()),
            "{other:?}"
        );
    }
}

/// `render` is refused when the line is parsed on a build without the `worker`
/// feature, as `join` is: a usage error (status 2, with the page), not a run-time error.
#[cfg(not(feature = "worker"))]
#[test]
fn render_is_a_usage_error_on_a_build_without_the_worker_feature() {
    let err = parse(&render_argv_base()).unwrap_err();
    assert!(err.contains("worker"), "{err}");
}
