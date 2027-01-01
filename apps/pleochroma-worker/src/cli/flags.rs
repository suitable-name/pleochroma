//! The flag table: every command of the program and the flags it takes.
//!
//! This table is the one list of flags. [`reject_unknown`] checks every subcommand's words
//! against it before the subcommand's parser runs, so the parser can only ever see a flag that
//! is listed here, and [`flag_table`] hands the same list to anything that must describe the
//! command line (the doc facts test compares the README, the help pages and the packaging files
//! with it).

use super::global::{CONFIG_FLAG, HEADLESS_FLAG, MINIMIZED_FLAG};
use crate::radv_workaround;

/// One flag: its spelling and whether the next word is its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlagSpec {
    /// The flag as typed, with the two leading dashes.
    pub name: &'static str,
    /// Whether the word after the flag is its value.
    pub takes_value: bool,
}

/// One command and the flags it accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandSpec {
    /// The words that select the command (`"serve"`, `"cert init"`); empty for the flags
    /// that stand before any command (`--headless`, `--version`, ...).
    pub name: &'static str,
    /// The flags of the command.
    pub flags: &'static [FlagSpec],
}

const fn switch(name: &'static str) -> FlagSpec {
    FlagSpec {
        name,
        takes_value: false,
    }
}

const fn valued(name: &'static str) -> FlagSpec {
    FlagSpec {
        name,
        takes_value: true,
    }
}

static COMMANDS: [CommandSpec; 10] = [
    CommandSpec {
        name: "",
        flags: &[
            switch("--help"),
            switch("--version"),
            switch("--licenses"),
            switch(HEADLESS_FLAG),
            switch(MINIMIZED_FLAG),
            valued(CONFIG_FLAG),
            switch("--no-update-check"),
            valued(radv_workaround::FLAG),
        ],
    },
    CommandSpec {
        name: "render",
        flags: &[
            valued("--scene"),
            valued("--engine"),
            valued("--out"),
            valued("--width"),
            valued("--height"),
            valued("--samples"),
            valued("--threads"),
            switch("--only-gpu"),
            switch("--only-cpu"),
        ],
    },
    CommandSpec {
        name: "serve",
        flags: &[
            valued("--bind"),
            valued("--threads"),
            switch("--allow-remote"),
            switch("--allow-remote-admin"),
            valued("--ca"),
            valued("--cert"),
            valued("--key"),
            valued("--allowlist"),
            switch("--trust-any-client-cert"),
            switch("--insecure-no-tls"),
            valued("--enroll-bind"),
            switch("--no-enroll"),
            valued("--worker-bind"),
            valued("--worker-enroll-bind"),
            switch("--no-workers"),
            valued("--worker-allowlist"),
            valued("--db"),
            switch("--no-library"),
            valued("--max-connections"),
            valued("--max-preauth-per-ip"),
            valued("--interactive-workers"),
            valued("--pin-interactive-worker"),
            valued("--max-job-memory-mib"),
            valued("--whole-image-secs"),
            valued("--whole-image-pixel-samples"),
            valued("--payload-encoding"),
            valued("--jobs-per-viewer"),
            switch("--render"),
            switch("--only-gpu"),
            switch("--only-cpu"),
        ],
    },
    CommandSpec {
        name: "join",
        flags: &[
            valued("--coordinator"),
            valued("--cert-dir"),
            valued("--slots"),
            valued("--threads"),
            valued("--token"),
            valued("--token-file"),
            valued("--enroll-addr"),
            valued("--payload-encoding"),
            switch("--only-gpu"),
            switch("--only-cpu"),
        ],
    },
    CommandSpec {
        name: "cert init",
        flags: &[valued("--dir")],
    },
    CommandSpec {
        name: "cert issue-server",
        flags: &[valued("--dir"), valued("--host"), valued("--ip")],
    },
    CommandSpec {
        name: "cert issue-client",
        flags: &[
            valued("--dir"),
            valued("--name"),
            valued("--out"),
            valued("--role"),
        ],
    },
    CommandSpec {
        name: "cert issue-token",
        flags: &[
            valued("--ca"),
            valued("--admin-addr"),
            valued("--name"),
            valued("--role"),
            valued("--address"),
            switch("--no-qr"),
        ],
    },
    CommandSpec {
        name: "cert claim",
        flags: &[
            valued("--token"),
            valued("--token-file"),
            valued("--addr"),
            valued("--out"),
        ],
    },
    // The `cert` group itself takes no flag; its five commands are listed above.
    CommandSpec {
        name: "cert",
        flags: &[],
    },
];

/// Every command of the program with the flags it accepts; the entry named `""` holds the
/// flags that stand before any command. This is the list [`reject_unknown`] enforces.
#[must_use]
pub fn flag_table() -> &'static [CommandSpec] {
    &COMMANDS
}

/// Refuses the first flag of `args` that `command` does not accept.
///
/// `command` is the table name (`"render"`, `"cert issue-token"`). A flag that takes a value
/// consumes the next word, whatever it looks like; words that do not start with a dash are left
/// to the command's own parser.
pub(super) fn reject_unknown(command: &str, args: &[String]) -> Result<(), String> {
    let Some(spec) = COMMANDS.iter().find(|spec| spec.name == command) else {
        return Ok(());
    };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if !word.starts_with('-') {
            continue;
        }
        match spec.flags.iter().find(|flag| flag.name == word) {
            Some(flag) if flag.takes_value => {
                let _ = words.next();
            }
            Some(_) => {}
            None => {
                return Err(format!(
                    "unknown flag {word:?} for \"{command}\" (see --help)"
                ));
            }
        }
    }
    Ok(())
}
