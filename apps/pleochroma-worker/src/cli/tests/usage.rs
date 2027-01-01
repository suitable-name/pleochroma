//! The text of the help pages: what the synopses show and what the pages say about themselves.

use crate::cli::HelpTopic;

/// Every page except the root one.
const COMMAND_PAGES: [HelpTopic; 9] = [
    HelpTopic::Render,
    HelpTopic::Serve,
    HelpTopic::Join,
    HelpTopic::Cert,
    HelpTopic::CertInit,
    HelpTopic::CertIssueServer,
    HelpTopic::CertIssueClient,
    HelpTopic::CertIssueToken,
    HelpTopic::CertClaim,
];

/// The help said `--headless` changes nothing while a build with a window warns that a
/// command without it is deprecated, and no synopsis showed it. Every synopsis line of a
/// command page, and the root page's command line, now carries it.
#[test]
fn every_synopsis_of_a_command_shows_headless() {
    for topic in COMMAND_PAGES {
        let page = topic.usage();
        let synopses: Vec<&str> = page
            .lines()
            .filter(|line| line.starts_with("    pleochroma-worker "))
            .collect();
        assert!(!synopses.is_empty(), "{topic:?} has no synopsis");
        for line in synopses {
            assert!(
                line.starts_with("    pleochroma-worker --headless "),
                "{topic:?}: {line}"
            );
        }
    }
    let root = HelpTopic::Root.usage();
    let line = root
        .lines()
        .find(|line| line.contains("<render|serve|join|cert>"))
        .expect("the root page names the four commands");
    assert!(line.contains("--headless"), "{line}");
}

/// The root page states the rule: required for a command in a build with a window,
/// accepted everywhere; and it no longer claims that nothing changes.
#[test]
fn the_root_page_states_when_headless_is_required() {
    let root = HelpTopic::Root.usage();
    assert!(root.contains("Required for every command"), "{root}");
    assert!(root.contains("Accepted everywhere"), "{root}");
    assert!(!root.contains("the same with or without it"), "{root}");
}

/// `render` has no hybrid split, and the synopsis names `--engine`.
#[test]
fn the_render_page_describes_what_render_does() {
    let page = HelpTopic::Render.usage();
    let synopsis = page
        .lines()
        .find(|line| line.starts_with("    pleochroma-worker "))
        .expect("a synopsis");
    assert!(synopsis.contains("[--engine <path|ray>]"), "{synopsis}");
    assert!(!page.contains("hybrid -- CPU and GPU"), "{page}");
    assert!(!page.contains("render_core::hybrid"), "{page}");
    assert!(page.contains("no hybrid CPU+GPU split"), "{page}");
    assert!(page.contains("Accepted for symmetry"), "{page}");
}

/// `render --help` says where the trace runs, and that `--only-gpu` and the default are
/// the same thing.
#[test]
fn the_render_page_says_gpu_with_cpu_fallback_and_that_only_gpu_is_the_default() {
    let page = HelpTopic::Render
        .usage()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        page.contains("on the GPU, with the CPU tracer as the fallback"),
        "{page}"
    );
    assert!(page.contains("it is the same as the default"), "{page}");
    assert!(
        page.contains("Default (neither flag given): the same as --only-gpu"),
        "{page}"
    );
}

/// The day the old form becomes an error is not decided, so the rule names no version
/// and no date.
#[test]
fn the_headless_rule_names_no_version_and_no_date() {
    let root = HelpTopic::Root.usage();
    let start = root.find("    --headless ").expect("the --headless entry");
    let end = root.find("    --minimized ").expect("the entry after it");
    let rule = &root[start..end];
    assert!(rule.contains("a later version"), "{rule}");
    assert!(!rule.chars().any(|c| c.is_ascii_digit()), "{rule}");
}

/// No page tells the history of the program ("no longer", "had by default before").
#[test]
fn no_page_carries_a_release_note() {
    for topic in std::iter::once(HelpTopic::Root).chain(COMMAND_PAGES) {
        let page = topic.usage();
        for history in ["RELEASE NOTE", "no longer renders", "had by default before"] {
            assert!(!page.contains(history), "{topic:?} says {history:?}");
        }
    }
}

/// `issue-client` names every role `issue-token` can issue, with its allowlist, and the
/// `issue-server` synopsis does not show `--host` and `--ip` as both required.
#[test]
fn the_cert_pages_match_the_roles_and_the_rule_for_names() {
    let cert = HelpTopic::Cert.usage();
    for file in [
        "allowlist-viewers.txt",
        "allowlist-workers.txt",
        "allowlist-monitors.txt",
        "allowlist-admins.txt",
    ] {
        assert!(cert.contains(file), "the cert page never names {file}");
    }
    let server = HelpTopic::CertIssueServer.usage();
    let synopsis = server
        .lines()
        .find(|line| line.starts_with("    pleochroma-worker "))
        .expect("a synopsis");
    assert!(
        synopsis.contains("[--host <name> ...] [--ip <addr> ...]"),
        "{synopsis}"
    );
    assert!(
        server.contains("at least one of either is required"),
        "{server}"
    );
}

/// The four rows of the root command table put the description in one column.
#[test]
fn the_root_command_table_has_one_description_column() {
    let root = HelpTopic::Root.usage();
    let rows: Vec<&str> = root
        .lines()
        .skip_while(|line| *line != "COMMANDS:")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .collect();
    assert!(rows.len() >= 4, "{rows:?}");
    for row in rows {
        let before = &row[..14];
        assert!(before.ends_with(' '), "{row}");
        assert!(
            !row[14..].starts_with(' '),
            "the description of this row does not start in column 14: {row}"
        );
    }
}

/// Every `serve` flag row that carries its description on the same line puts it in one
/// column (the column of the longest names, `--worker-allowlist <path> `).
#[test]
fn the_serve_flag_rows_have_one_description_column() {
    const INDENT: usize = "    ".len();
    let page = HelpTopic::Serve.usage();
    let mut checked = 0;
    for row in page.lines().filter(|line| line.starts_with("    --")) {
        // The gap after the flag name, not the indent the row starts with.
        let Some(gap) = row[INDENT..].find("  ").map(|at| INDENT + at) else {
            continue;
        };
        let spaces = row[gap..].len() - row[gap..].trim_start().len();
        if gap + spaces >= row.len() {
            continue;
        }
        assert_eq!(gap + spaces, 30, "{row}");
        checked += 1;
    }
    assert!(checked >= 15, "only {checked} rows were checked");
}
