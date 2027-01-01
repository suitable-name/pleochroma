//! The RADV scheduler workaround switch of the worker: `--radv-workaround <on|off>` (any
//! command) and the environment variable `PLEOCHROMA_RADV_WORKAROUND`.
//!
//! Mesa's RADV driver (the open AMD Vulkan driver) mis-schedules the GPU megakernel, so some
//! zoned stones and stones with oriented inclusions render wrong; `ACO_DEBUG=nosched` makes
//! the driver correct at about 10 % lower GPU speed (`pleochroma::renderer::gpu_driver`
//! explains it and does the environment step). A headless worker has nobody to ask, so the
//! switch has a default: ON on a Linux machine with an AMD GPU on the `amdgpu` kernel driver
//! (`gpu_driver::amd_gpu_present`, read from sysfs before the GPU is touched), because a worker
//! that renders wrong pictures is worse than one that is 10 % slower; OFF everywhere else, so
//! an NVIDIA or Intel server is left exactly as it is. A user-set `ACO_DEBUG` always wins.
//! Only a `gpu` build acts on it.
//!
//! This file is the pure part (parsing, no GPU or `pleochroma` types); `main` applies it.

use std::ffi::OsStr;

/// The command-line flag.
pub const FLAG: &str = "--radv-workaround";

/// The environment variable (`on` or `off`); the flag wins over it.
pub const ENV: &str = "PLEOCHROMA_RADV_WORKAROUND";

/// Reads `on` / `off` (also `true`/`false`, `1`/`0`, `yes`/`no`; any case).
fn parse_switch(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// Whether this build on this platform acts on the switch at all.
///
/// That is a `gpu` build on Linux (the RADV driver is a Linux driver). Everywhere else the switch does nothing, so a bad value of
/// the environment variable is not worth stopping a command for.
pub const ACTS_HERE: bool = cfg!(all(feature = "gpu", target_os = "linux"));

/// Removes every [`FLAG`] from `args` and says whether the workaround is wanted.
///
/// The flag is `--radv-workaround on` or `--radv-workaround=on`; the last flag wins over
/// `env_value` (the value of [`ENV`]). `None` when neither is given: the caller then decides
/// by the hardware. An environment variable that is set but empty counts as unset, as
/// `XDG_CACHE_HOME` and `ACO_DEBUG` do.
///
/// # Errors
///
/// A message when the flag has no value or a value other than `on`/`off`, or, in a build and on
/// a platform that act on the switch ([`ACTS_HERE`]), when the environment variable holds one.
pub fn take_setting(
    args: &mut Vec<String>,
    env_value: Option<&OsStr>,
) -> Result<Option<bool>, String> {
    take_setting_for(args, env_value, ACTS_HERE)
}

/// [`take_setting`] with the platform question answered by the caller (`acts`), so a test can
/// ask both ways.
///
/// # Errors
///
/// As [`take_setting`].
pub fn take_setting_for(
    args: &mut Vec<String>,
    env_value: Option<&OsStr>,
    acts: bool,
) -> Result<Option<bool>, String> {
    let mut from_flag = None;
    let mut index = 0;
    while index < args.len() {
        let value = if args[index] == FLAG {
            args.remove(index);
            if index >= args.len() {
                return Err(format!("{FLAG} needs a value: on or off"));
            }
            args.remove(index)
        } else if let Some(value) = args[index].strip_prefix(&format!("{FLAG}=")) {
            let value = value.to_owned();
            args.remove(index);
            value
        } else {
            index += 1;
            continue;
        };
        from_flag = Some(
            parse_switch(&value).ok_or_else(|| format!("{FLAG} takes on or off, not {value:?}"))?,
        );
    }
    if from_flag.is_some() {
        return Ok(from_flag);
    }
    let Some(text) = env_value.map(OsStr::to_string_lossy) else {
        return Ok(None);
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    match parse_switch(&text) {
        Some(switch) => Ok(Some(switch)),
        None if acts => Err(format!("{ENV} takes on or off, not {text:?}")),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn without_flag_or_variable_the_hardware_decides() {
        let mut args = argv(&["serve", "--render"]);
        assert_eq!(take_setting(&mut args, None), Ok(None));
        assert_eq!(
            args,
            argv(&["serve", "--render"]),
            "nothing else is touched"
        );
    }

    #[test]
    fn the_flag_is_removed_in_both_spellings_and_the_last_one_wins() {
        let mut args = argv(&[
            "--radv-workaround",
            "off",
            "serve",
            "--radv-workaround=on",
            "x",
        ]);
        assert_eq!(take_setting(&mut args, None), Ok(Some(true)));
        assert_eq!(args, argv(&["serve", "x"]));

        let mut args = argv(&["join", "--radv-workaround=OFF"]);
        assert_eq!(take_setting(&mut args, None), Ok(Some(false)));
        assert_eq!(args, argv(&["join"]));
    }

    #[test]
    fn the_flag_beats_the_environment_which_beats_the_hardware() {
        let off = OsStr::new("off");
        let mut args = argv(&["serve"]);
        assert_eq!(take_setting(&mut args, Some(off)), Ok(Some(false)));
        let mut args = argv(&["--radv-workaround", "on"]);
        assert_eq!(take_setting(&mut args, Some(off)), Ok(Some(true)));
        let mut args = argv(&[]);
        assert_eq!(
            take_setting(&mut args, Some(OsStr::new("1"))),
            Ok(Some(true))
        );
    }

    #[test]
    fn a_bad_value_is_an_error_not_a_guess() {
        assert!(take_setting(&mut argv(&["--radv-workaround"]), None).is_err());
        assert!(take_setting(&mut argv(&["--radv-workaround", "maybe"]), None).is_err());
        assert!(take_setting(&mut argv(&["--radv-workaround="]), None).is_err());
        assert!(take_setting_for(&mut argv(&[]), Some(OsStr::new("sometimes")), true).is_err());
    }

    /// `PLEOCHROMA_RADV_WORKAROUND=` (set and empty, common in unit files and CI) is
    /// unset, not an error that ends every command with status 2.
    #[test]
    fn an_empty_variable_counts_as_unset() {
        for acts in [true, false] {
            for empty in ["", "   ", "\t"] {
                let mut args = argv(&["serve"]);
                assert_eq!(
                    take_setting_for(&mut args, Some(OsStr::new(empty)), acts),
                    Ok(None),
                    "{empty:?} acts={acts}"
                );
                assert_eq!(args, argv(&["serve"]));
            }
        }
    }

    /// The build and platform of the program decide whether a bad variable stops it.
    /// Fails when `take_setting` no longer asks about them.
    #[test]
    fn take_setting_stops_on_a_bad_variable_only_in_a_build_that_acts() {
        let result = take_setting(&mut argv(&["serve"]), Some(OsStr::new("sometimes")));
        assert_eq!(
            result.is_err(),
            cfg!(all(feature = "gpu", target_os = "linux")),
            "{result:?}"
        );
    }

    /// Where the switch does nothing (not a `gpu` build on Linux), a variable with a bad
    /// value does not stop a command either; a good value is still read. The flag typed on the
    /// command line is checked everywhere.
    #[test]
    fn a_bad_variable_stops_a_command_only_where_the_switch_acts() {
        let bad = Some(OsStr::new("sometimes"));
        assert!(take_setting_for(&mut argv(&["serve"]), bad, true).is_err());
        assert_eq!(
            take_setting_for(&mut argv(&["serve"]), bad, false),
            Ok(None)
        );
        assert_eq!(
            take_setting_for(&mut argv(&[]), Some(OsStr::new("off")), false),
            Ok(Some(false))
        );
        assert!(take_setting_for(&mut argv(&["--radv-workaround", "maybe"]), None, false).is_err());
    }
}
