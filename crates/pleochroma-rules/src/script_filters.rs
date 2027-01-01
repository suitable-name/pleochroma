//! The `cargo test` commands and filters of a run script.
//!
//! A `cargo test` filter that matches nothing passes silently, so a renamed module or test would
//! turn a script step into a step that runs zero tests. A package pins its own half: it takes the
//! filters of the script steps that name it and checks them against the test paths of its own
//! sources (see `test_paths`). The functions here are pure string functions.

/// The test selection of every step of a run script, written as a `cargo test` command.
///
/// A step is one logical line (backslash continuations joined) of the form
/// `pin_step NAME cpu|gpu|write PACKAGE lib|test:TARGET FILTER... [FLAG...]`. The command is
/// `cargo test -p PACKAGE --lib|--test TARGET -- ...` with the filters and flags of the step;
/// a `write` step also carries `--ignored`. The script adds the shared build's arguments
/// itself, so they are not part of the command.
#[must_use]
pub fn cargo_test_commands(script: &str) -> Vec<String> {
    script
        .replace("\r\n", "\n")
        .replace("\\\n", " ")
        .lines()
        .filter_map(step_command)
        .collect()
}

/// The command of one logical line, when it is a step.
fn step_command(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    if words.next()? != "pin_step" {
        return None;
    }
    let (_name, device, package, target) =
        (words.next()?, words.next()?, words.next()?, words.next()?);
    let mut command = vec!["cargo", "test", "-p", package];
    match target.strip_prefix("test:") {
        Some(name) => command.extend(["--test", name]),
        None => command.push("--lib"),
    }
    command.push("--");
    if device == "write" {
        command.push("--ignored");
    }
    command.extend(words);
    Some(command.join(" "))
}

/// The test filters of one `cargo test` command: its positional arguments, before or after
/// `--`. Flags are skipped together with the value of those that take one.
#[must_use]
pub fn filters_of(command: &str) -> Vec<String> {
    let mut filters = Vec::new();
    let mut tokens = command.split_whitespace().skip(2);
    while let Some(token) = tokens.next() {
        if matches!(token, "-p" | "--features" | "--test" | "--test-threads") {
            tokens.next();
        } else if !token.starts_with('-') {
            filters.push(token.to_owned());
        }
    }
    filters
}

/// The package a `cargo test` command names with `-p`, if any.
#[must_use]
pub fn package_of(command: &str) -> Option<&str> {
    let mut tokens = command.split_whitespace();
    while let Some(token) = tokens.next() {
        if token == "-p" {
            return tokens.next();
        }
    }
    None
}

/// The filters of every `cargo test` line of `script` whose `-p` is exactly `package`.
#[must_use]
pub fn cargo_test_filters(script: &str, package: &str) -> Vec<String> {
    cargo_test_commands(script)
        .iter()
        .filter(|command| package_of(command) == Some(package))
        .flat_map(|command| filters_of(command))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{cargo_test_commands, cargo_test_filters};

    fn sample() -> String {
        [
            "# pin_step commented cpu pleochroma lib commented::out",
            "pin_step() {",
            "pin_step one cpu pleochroma lib \\",
            "    a::b c::d",
            "    pin_step two gpu pleochroma-cut lib gui::e --include-ignored",
            "pin_step three cpu pleochroma-net test:t f::g",
            "pin_step four write pleochroma-vault lib write_it",
            "cargo test -p pleochroma --lib -- plain::cargo",
        ]
        .join("\r\n")
    }

    /// The filters of a script line belong to the package its `-p` names exactly.
    #[test]
    fn the_filters_of_a_package_are_those_of_its_own_lines() {
        let script = sample();
        assert_eq!(cargo_test_filters(&script, "pleochroma"), ["a::b", "c::d"]);
        assert_eq!(cargo_test_filters(&script, "pleochroma-cut"), ["gui::e"]);
        assert_eq!(cargo_test_filters(&script, "pleochroma-net"), ["f::g"]);
        assert_eq!(
            cargo_test_filters(&script, "pleochroma-cut-core"),
            [] as [String; 0]
        );
    }

    /// A step names its crate, target and flags; a `write` step runs the ignored writer.
    #[test]
    fn a_step_reads_as_the_cargo_command_of_its_selection() {
        assert_eq!(
            cargo_test_commands(&sample())[1..],
            [
                "cargo test -p pleochroma-cut --lib -- gui::e --include-ignored",
                "cargo test -p pleochroma-net --test t -- f::g",
                "cargo test -p pleochroma-vault --lib -- --ignored write_it",
            ]
        );
    }
}
