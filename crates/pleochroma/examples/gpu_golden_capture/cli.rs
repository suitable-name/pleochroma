//! The command line of `gpu_golden_capture`.
//!
//! The usage text, the parsed command and the argument parser, and the date text a capture
//! records. Split out of `main.rs`, which runs the commands.

use std::path::PathBuf;

use crate::meta::Waivers;

const USAGE: &str = "Usage:
  gpu_golden_capture capture --out <dir> [--pipeline <megakernel|staged|event>] [--date <str>]
  gpu_golden_capture compare <dir_a> <dir_b> [--allow-shader-change] [--allow-adapter-mismatch]

capture needs a missing or empty <dir>. compare refuses (exit 2) when the two meta.json files
show different scenes, a different adapter or driver, or (within one pipeline) a different
shader hash. --allow-shader-change accepts the shader hash, --allow-adapter-mismatch the adapter
and the driver; different scenes are never accepted.";

pub enum CliCommand {
    Capture {
        out_dir: PathBuf,
        pipeline: String,
        date: Option<String>,
    },
    Compare {
        path_a: PathBuf,
        path_b: PathBuf,
        waivers: Waivers,
    },
}

pub fn parse_cli(mut args: impl Iterator<Item = String>) -> Result<CliCommand, String> {
    let cmd = args
        .next()
        .ok_or_else(|| "missing command (expected 'capture' or 'compare')".to_string())?;

    match cmd.as_str() {
        "capture" => {
            let mut out_dir: Option<PathBuf> = None;
            let mut pipeline = "megakernel".to_string();
            let mut date: Option<String> = None;

            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--out" => {
                        let val = args
                            .next()
                            .ok_or_else(|| "--out requires a directory path".to_string())?;
                        out_dir = Some(PathBuf::from(val));
                    }
                    "--pipeline" => {
                        let val = args.next().ok_or_else(|| {
                            "--pipeline requires an argument ('megakernel', 'staged' or 'event')"
                                .to_string()
                        })?;
                        pipeline = val;
                    }
                    "--date" => {
                        let val = args
                            .next()
                            .ok_or_else(|| "--date requires an argument".to_string())?;
                        date = Some(val);
                    }
                    other => {
                        return Err(format!("unknown option '{other}' for capture"));
                    }
                }
            }

            let out_dir =
                out_dir.ok_or_else(|| "missing required argument '--out <dir>'".to_string())?;
            Ok(CliCommand::Capture {
                out_dir,
                pipeline,
                date,
            })
        }
        "compare" => {
            let mut positional: Vec<String> = Vec::new();
            let mut waivers = Waivers::default();
            for arg in args {
                if arg == "--allow-shader-change" {
                    waivers.shader_change = true;
                } else if arg == "--allow-adapter-mismatch" {
                    waivers.adapter = true;
                } else if arg.starts_with("--") {
                    return Err(format!("unknown option '{arg}' for compare"));
                } else {
                    positional.push(arg);
                }
            }
            let mut positional = positional.into_iter();
            let path_a = positional
                .next()
                .ok_or_else(|| "missing first argument <a> for compare".to_string())?;
            let path_b = positional
                .next()
                .ok_or_else(|| "missing second argument <b> for compare".to_string())?;
            if positional.next().is_some() {
                return Err("compare takes exactly two paths".to_string());
            }
            Ok(CliCommand::Compare {
                path_a: PathBuf::from(path_a),
                path_b: PathBuf::from(path_b),
                waivers,
            })
        }
        "help" | "-h" | "--help" => Err(USAGE.to_string()),
        other => Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
}

pub fn get_date_string(date_override: Option<String>) -> String {
    date_override.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or_else(
                |_| "unknown-date".to_string(),
                |dur| format!("unix-timestamp-{}", dur.as_secs()),
            )
    })
}
