//! Parser tests for `crate::cli`, one file per subcommand family.
//!
//! - [`help`]: `--help` resolution and unknown subcommands;
//! - [`render`]: the one-shot `render` subcommand;
//! - [`serve`]: the coordinator (`serve`) flags;
//! - [`cert`]: the `cert` sub-subcommands;
//! - [`join`]: the `join` subcommand;
//! - [`log_stream`]: which stream carries the log;
//! - [`global`]: `--headless`, `--minimized`, `--config` and the launch decision;
//! - [`update_start`]: the new-version check through the program's start;
//! - [`usage`]: the text of the help pages;
//! - [`values`]: what a flag takes as its value.

mod cert;
mod global;
mod help;
mod join;
mod log_stream;
mod render;
mod serve;
mod serve_combinations;
mod serve_config;
mod start_order;
mod token_input;
mod update_start;
mod usage;
mod values;
