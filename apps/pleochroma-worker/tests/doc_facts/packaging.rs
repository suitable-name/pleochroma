//! Check 5: the service files run the program with flags and paths the program has.
//!
//! A systemd unit carries its command in `ExecStart=`; an `OpenRC` init script carries
//! `command_args="--headless serve ${coordinator_args}"` and the sibling `.confd` file defines
//! the variable. Both are turned into the command line they run and checked like a README
//! example: it parses with the real parser, passes `--headless`, and names the files the program
//! itself writes (the certificate files, the worker certificate folder) by the names the code uses.

use super::{
    cli_checks::without_global_flags,
    tree::{Doc, worker_dir},
};
use pleochroma_worker::{
    cli::{self, Command, DEFAULT_JOIN_CERT_DIR, HEADLESS_FLAG},
    pki::{CA_CERT_FILE, SERVER_CERT_FILE, SERVER_KEY_FILE},
};
use std::{fs, path::Path};

/// One command a service file runs.
struct Service {
    place: String,
    binary: String,
    args: Vec<String>,
    working_dir: String,
}

/// The value of `NAME="..."` (the quotes may span lines with `\` continuations).
fn shell_value(text: &str, name: &str) -> Option<String> {
    let start = text.find(&format!("\n{name}=\""))? + name.len() + 3;
    let rest = &text[start..];
    let end = rest.find('"')?;
    Some(rest[..end].replace("\\\n", " "))
}

/// The value of a line `key=value` of a unit file or script, quotes removed.
fn line_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .map(|value| value.trim_matches('"').to_owned())
}

fn systemd_service(doc: &Doc) -> Option<Service> {
    let at = doc.text.find("\nExecStart=")? + "\nExecStart=".len();
    let mut command = String::new();
    for line in doc.text[at..].lines() {
        command.push(' ');
        command.push_str(line.trim_end_matches('\\').trim());
        if !line.ends_with('\\') {
            break;
        }
    }
    let mut words = command.split_whitespace().map(str::to_owned);
    Some(Service {
        place: doc.rel.clone(),
        binary: words.next()?,
        args: words.collect(),
        working_dir: line_value(&doc.text, "WorkingDirectory")?,
    })
}

fn openrc_service(doc: &Doc) -> Option<Service> {
    let command_args = shell_value(&doc.text, "command_args")?;
    let confd = fs::read_to_string(worker_dir().join(format!("{}.confd", doc.rel)))
        .ok()?
        .replace("\r\n", "\n");
    let mut expanded = command_args;
    while let Some(open) = expanded.find("${") {
        let close = open + expanded[open..].find('}')?;
        let name = expanded[open + 2..close].to_owned();
        let value = shell_value(&format!("\n{confd}"), &name)?;
        expanded.replace_range(open..=close, &value);
    }
    Some(Service {
        place: doc.rel.clone(),
        binary: line_value(&doc.text, "command")?,
        args: expanded.split_whitespace().map(str::to_owned).collect(),
        working_dir: line_value(&doc.text, "directory")?,
    })
}

/// The commands the packaging files run.
fn services(docs: &[Doc]) -> Vec<Service> {
    let mut found = Vec::new();
    for doc in docs.iter().filter(|doc| doc.rel.starts_with("packaging/")) {
        if doc.rel.ends_with(".service") {
            found.extend(systemd_service(doc));
        } else if doc.text.starts_with("#!/sbin/openrc-run") {
            found.extend(openrc_service(doc));
        }
    }
    found
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// What the program writes or reads under a name of its own must carry that name in the service
/// file too; every absolute path stays below the service's working folder.
fn path_problems(service: &Service, command: &Command) -> Vec<String> {
    let mut problems = Vec::new();
    let mut expect = |what: &str, got: Option<&Path>, want: &str| {
        if let Some(path) = got
            && file_name(path) != want
        {
            problems.push(format!(
                "{}: passes {what} {}, but the program's file is named {want}",
                service.place,
                path.display()
            ));
        }
    };
    match command {
        Command::Serve(args) => {
            expect("--ca", args.ca.as_deref(), CA_CERT_FILE);
            expect("--cert", args.cert.as_deref(), SERVER_CERT_FILE);
            expect("--key", args.key.as_deref(), SERVER_KEY_FILE);
        }
        Command::Join(args) => {
            expect(
                "--cert-dir",
                Some(args.cert_dir.as_path()),
                DEFAULT_JOIN_CERT_DIR,
            );
        }
        _ => {}
    }
    for word in service.args.iter().filter(|word| word.starts_with('/')) {
        if !word.starts_with(&service.working_dir) {
            problems.push(format!(
                "{}: passes {word}, which is outside the working folder {}",
                service.place, service.working_dir
            ));
        }
    }
    problems
}

/// The program names `Cargo.toml` builds.
fn bin_names() -> Vec<String> {
    let manifest = fs::read_to_string(worker_dir().join("Cargo.toml")).unwrap_or_default();
    let mut names = Vec::new();
    let mut in_bin = false;
    for line in manifest.lines() {
        if line.starts_with('[') {
            in_bin = line.trim() == "[[bin]]";
        } else if in_bin
            && let Some(("name", value)) = line.split_once('=').map(|(k, v)| (k.trim(), v.trim()))
        {
            names.push(value.trim_matches('"').to_owned());
        }
    }
    names
}

/// Check 5.
pub fn service_problems(docs: &[Doc]) -> Vec<String> {
    let found = services(docs);
    let mut problems = Vec::new();
    if found.len() != 4 {
        problems.push(format!(
            "packaging/ should hold four service commands (two units, two init scripts), found {}",
            found.len()
        ));
    }
    let bins = bin_names();
    for service in &found {
        if !bins.contains(&file_name(Path::new(&service.binary))) {
            problems.push(format!(
                "{}: runs {}, which is no program Cargo.toml builds ({bins:?})",
                service.place, service.binary
            ));
        }
        if !service.args.iter().any(|word| word == HEADLESS_FLAG) {
            problems.push(format!("{}: does not pass {HEADLESS_FLAG}", service.place));
        }
        let argv = without_global_flags(&service.args);
        match cli::parse(&argv) {
            Ok(command) => problems.extend(path_problems(service, &command)),
            Err(message) if message.contains("feature") => {}
            Err(message) => problems.push(format!(
                "{}: the command {:?} does not parse: {message}",
                service.place,
                argv.join(" ")
            )),
        }
    }
    problems
}
