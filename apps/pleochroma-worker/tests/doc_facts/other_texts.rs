//! Workspace text that describes the worker, including the coordinator-window manual,
//! GPU and update documentation, and the worker's logging source. The facts table checks
//! literal values, and the checks below cover longer statements and their source.

use super::{
    cli_checks,
    facts::{Fact, row, val},
    tree::{Doc, workspace_dir},
};
#[cfg(feature = "worker")]
use pleochroma_net::admin::status::SettingsPatch;
use pleochroma_worker::{cli, settings::log::WRITER_THREAD};
use std::{fs, path::Path};

/// The manual chapter about the coordinator window.
pub const MANUAL: &str = "apps/pleochroma-cut/docs/manual/30-the-coordinator-window.md";
/// The module that sets the GPU driver variables for the worker and the other programs.
pub const GPU_DRIVER: &str = "crates/pleochroma/src/renderer/gpu_driver.rs";
/// The update check the worker's command line and window use.
pub const UPDATE_LIB: &str = "crates/pleochroma-update/src/lib.rs";

const LOG_LAYERS: &str = "apps/pleochroma-worker/src/settings/log/layers.rs";
const ADD_DIALOG: &str = "apps/pleochroma-worker/ui/pages/render_add_dialog.slint";
const RENDER_PAGE: &str = "apps/pleochroma-worker/ui/pages/render.slint";
const SETTINGS_SECTIONS: &str = "apps/pleochroma-worker/ui/pages/settings_sections.slint";
const ADD_COORDINATOR: &str = "apps/pleochroma-worker/ui/add_coordinator.slint";
const TRAY: &str = "apps/pleochroma-worker/src/platform/tray.rs";
const FRAME: &str = "apps/pleochroma-worker/ui/frame.slint";
const SETTINGS_PAGE: &str = "apps/pleochroma-worker/src/gui/pages/settings.rs";
const PAIR_DIALOG: &str = "apps/pleochroma-worker/ui/pair_dialog.slint";
const CUT_APP: &str = "apps/pleochroma-cut/ui/app.slint";
const CUT_REMOTE_DIALOG: &str = "apps/pleochroma-cut/ui/components/remote_worker_dialog.slint";
const CUT_PAIRING_LINK: &str =
    "apps/pleochroma-cut/ui/components/remote_worker_dialog/pairing_link.slint";

/// The sections of the settings page: the name of the manual's bullet and the component.
const SECTIONS: [(&str, &str); 5] = [
    ("Network", "NetworkSection"),
    ("Security", "SecuritySection"),
    ("Performance", "PerformanceSection"),
    ("Storage", "StorageSection"),
    ("Advanced", "AdvancedSection"),
];

fn read(rel: &str) -> String {
    let path = workspace_dir().join(rel);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
        .replace("\r\n", "\n")
}

fn workspace_doc(rel: &str) -> Doc {
    Doc {
        rel: rel.to_owned(),
        path: workspace_dir().join(rel),
        text: read(rel),
    }
}

fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// The files read by the facts table and the related checks.
pub fn docs() -> Vec<Doc> {
    [MANUAL, GPU_DRIVER, UPDATE_LIB, LOG_LAYERS]
        .into_iter()
        .map(workspace_doc)
        .collect()
}

/// Rows of the facts table for these files.
pub fn rows() -> Vec<Fact> {
    vec![row(
        LOG_LAYERS,
        "pub const WRITER_THREAD: &str = \"{}\";",
        vec![val(&WRITER_THREAD)],
    )]
}

/// Every flag and command the manual names exists in the program's flag table.
pub fn manual_command_problems() -> Vec<String> {
    let manual = [workspace_doc(MANUAL)];
    let mut problems = cli_checks::unknown_flags(&manual);
    problems.extend(cli_checks::span_command_problems(&manual));
    problems
}

/// The manual's `cert issue-token` line names every flag the parser requires, and the manual
/// names no version number of the program.
pub fn issue_token_problems() -> Vec<String> {
    let manual = collapsed(&read(MANUAL));
    let mut problems = Vec::new();
    let line = "pleochroma-worker --headless cert issue-token --ca <ca.pem> --admin-addr <host:port> --role admin --name <name>";
    if !manual.contains(line) {
        problems.push(format!("the manual no longer shows {line:?}"));
    }
    let full = [
        "cert",
        "issue-token",
        "--ca",
        "ca.pem",
        "--admin-addr",
        "127.0.0.1:7879",
        "--role",
        "admin",
        "--name",
        "Laptop",
    ];
    if let Err(message) = cli::parse(&argv(&full)) {
        problems.push(format!("the line of the manual does not parse: {message}"));
    }
    for required in ["--ca", "--admin-addr"] {
        let position = full.iter().position(|word| *word == required).unwrap_or(0);
        let mut words = full.to_vec();
        words.drain(position..=position + 1);
        if cli::parse(&argv(&words)).is_ok() {
            problems.push(format!("the parser no longer requires {required}"));
        }
    }
    if manual.contains("0.12") {
        problems.push("the manual names a version number of the program".to_owned());
    }
    problems
}

/// The manual quotes the render computer dialog as the window says it, and the page that lists
/// the allowed render computers exists. The Devices page lists no render computers: the unit
/// test `workers_stay_off_the_devices_page` (src/gui/pages/devices.rs) holds that.
pub fn render_dialog_problems() -> Vec<String> {
    let manual = collapsed(&read(MANUAL));
    let dialog = collapsed(&read(ADD_DIALOG));
    let page = read(RENDER_PAGE);
    let sentence = "It shows under Allowed render computers and joins when it starts. Rename it or remove its access there.";
    let mut problems = Vec::new();
    if !dialog.contains(sentence) {
        problems
            .push("the render computer dialog no longer says what the manual quotes".to_owned());
    }
    if !manual.contains(sentence) {
        problems.push("the manual does not quote the render computer dialog".to_owned());
    }
    if manual.contains("remove it in Devices") {
        problems.push("the manual sends render computers to the Devices page".to_owned());
    }
    if !page.contains("label: \"ALLOWED RENDER COMPUTERS\"") {
        problems.push("the Render computers page has no allowed list".to_owned());
    }
    problems
}

/// The settings a remote administrator can change (the fields of `SettingsPatch`) are the ones
/// the manual lists; a new or removed field fails here until the manual is read again.
///
/// Needs `serde_json`, which only a `worker` build has.
#[cfg(feature = "worker")]
pub fn remote_settings_problems() -> Vec<String> {
    let expected = [
        "accept_render_computers",
        "allow_pairing",
        "cache_size_mib",
        "cpu_threads",
        "discovery",
        "display_name",
        "interactive_workers",
        "job_retention_days",
        "jobs_per_device",
        "max_job_memory_mib",
        "network_compression",
        "pinned_worker",
        "render_enabled",
        "render_mode",
        "render_threads",
        "whole_image_pixels",
        "whole_image_seconds",
    ];
    let value = serde_json::to_value(SettingsPatch::default()).expect("the patch serializes");
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("the patch is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    let mut problems = Vec::new();
    if keys != expected {
        problems.push(format!(
            "a remote administrator can change {keys:?}; the manual lists {expected:?}"
        ));
    }
    let manual = collapsed(&read(MANUAL));
    for phrase in [
        "the **Name**, the **Performance** and **Storage** values",
        "**Allow pairing new devices**",
        "**Announce this coordinator on the network**",
        "the own render lane (**Render on this computer** with its mode and threads)",
        "**Accept any client certificate** and the **General** choices other than the **Name**",
    ] {
        if !manual.contains(phrase) {
            problems.push(format!("the manual no longer says {phrase:?}"));
        }
    }
    problems
}

/// The update check's constant says the command line does not wait for the request. The tests of
/// `pleochroma-update` (`a_fresh_answer_overrides_the_cached_notice`, whose last case is a
/// request that never answers) hold the behavior. U1, `the_worker_window_uses_the_daily_check`,
/// is the rows of `window_update_check_problems`: the window starts the same daily check as a
/// command, through `start_cli_check_clocked` and `report_when_known`, and the README says so. The
/// behavior of that start is held by `window_starts_ask_once_a_day_and_report_once` of the
/// worker's `cli` tests; these rows hold the source and the texts.
pub fn update_check_problems() -> Vec<String> {
    let text = collapsed(&read(UPDATE_LIB));
    let mut problems = Vec::new();
    if !text.contains("The tool does not wait for it:") {
        problems.push("CLI_TIMEOUT no longer says the tool does not wait".to_owned());
    }
    if text.contains("(it waits for it)") {
        problems.push("CLI_TIMEOUT says the tool waits".to_owned());
    }
    if text.contains("fn cli_notice") {
        problems.push("the update crate has a blocking cli_notice again".to_owned());
    }
    problems.extend(window_update_check_problems());
    problems
}

/// U1, `the_worker_window_uses_the_daily_check`: the worker's `start_update_check` asks through
/// `start_cli_check_clocked` once and reports through `report_when_known`, with no blocking helper,
/// the program passes it the system sources, and the README names the daily rule for the window.
fn window_update_check_problems() -> Vec<String> {
    let source = read("apps/pleochroma-worker/src/cli/update_check.rs");
    let body = source
        .split_once("pub fn start_update_check")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .map_or("", |(body, _)| body);
    let mut problems = Vec::new();
    if body.is_empty() {
        problems.push("update_check.rs: start_update_check was not found".to_owned());
    }
    if body
        .matches("pleochroma_update::start_cli_check_clocked(")
        .count()
        != 1
    {
        problems.push("start_update_check must call start_cli_check_clocked exactly once".to_owned());
    }
    let main = read("apps/pleochroma-worker/src/main.rs");
    let call = "cli::start_update_check(wanted, window, cli::system_update_sources())";
    if !main.contains(call) {
        problems
            .push("main.rs: the program must start the check with the system sources".to_owned());
    }
    if !body.contains(".report_when_known(") {
        problems.push("the window must report through report_when_known".to_owned());
    }
    for forbidden in ["cli_notice", "pleochroma_update::check(", "fetch_latest"] {
        if body.contains(forbidden) {
            problems.push(format!("start_update_check names {forbidden:?}"));
        }
    }
    let readme = collapsed(&read("apps/pleochroma-worker/README.md"));
    if !readme.contains("**The window** asks at most once every 24 hours") {
        problems.push("the README does not give the window the daily rule".to_owned());
    }
    if readme.contains("asks once at each start") {
        problems.push("the README says the window asks at each start".to_owned());
    }
    problems
}

/// The driver documents the process-wide safety obligation of applying the workaround.
pub fn gpu_driver_problems() -> Vec<String> {
    let text = collapsed(&read(GPU_DRIVER));
    let mut problems = Vec::new();
    if !text.contains("pub unsafe fn apply(") {
        problems.push("gpu_driver.rs: apply must require an unsafe call".to_owned());
    }
    if !text.contains("exclusive process-wide access to the environment")
        || !text.contains("reads and writes in native code")
    {
        problems.push("gpu_driver.rs: apply must document exclusive environment access".to_owned());
    }
    problems
}

/// The actual worker binary owns the call in its entry point and uses the named file writer.
pub fn main_rs_radv_problems() -> Vec<String> {
    let main = read("apps/pleochroma-worker/src/main.rs");
    let body = main
        .split_once("\nfn main() {")
        .and_then(|(_, tail)| tail.split_once("\n}\n"))
        .map_or("", |(body, _)| body);
    let mut problems = Vec::new();
    if main.matches("gpu_driver::apply(").count() != 1
        || !body.contains("unsafe { gpu_driver::apply(")
        || !body.contains("exclusive process-wide access")
    {
        problems.push("main.rs: the worker must apply RADV at its startup entry point".to_owned());
    }
    if !read(LOG_LAYERS).contains("spawn_named(WRITER_THREAD,") {
        problems.push("layers.rs: the file writer must use WRITER_THREAD".to_owned());
    }
    problems
}

/// The card titles of one component of the settings page, in order.
fn card_titles(source: &str, component: &str) -> Vec<String> {
    let Some((_, rest)) = source.split_once(&format!("export component {component} ")) else {
        return Vec::new();
    };
    let body = rest
        .split_once("\nexport component ")
        .map_or(rest, |(body, _)| body);
    body.split("title: \"")
        .skip(1)
        .filter_map(|tail| tail.split_once('"').map(|(card, _)| card.to_owned()))
        .collect()
}

/// The text of the bullet `- **name.**` of the manual, white space collapsed.
fn settings_bullet(manual: &str, name: &str) -> Option<String> {
    let start = manual.find(&format!("\n- **{name}.**"))? + 1;
    let rest = &manual[start..];
    let end = ["\n- **", "\n\n"]
        .iter()
        .filter_map(|mark| rest.find(mark))
        .min()
        .unwrap_or(rest.len());
    Some(collapsed(&rest[..end]))
}

/// What is wrong between the cards of the window and the bullets of the manual.
fn section_problems(source: &str, manual: &str) -> Vec<String> {
    let bullets: Vec<(&str, Option<String>)> = SECTIONS
        .iter()
        .map(|&(name, _)| (name, settings_bullet(manual, name)))
        .collect();
    let mut problems = Vec::new();
    for (&(name, component), (_, own)) in SECTIONS.iter().zip(&bullets) {
        let mut cards = card_titles(source, component);
        if cards.is_empty() {
            problems.push(format!("the settings page has no cards in {component}"));
        }
        if own.is_none() {
            problems.push(format!("the manual has no bullet {name}"));
        }
        // The security section mounts the remote administration cards above its own.
        if name == "Security"
            && let Some(first) = card_titles(source, "RemoteAdminCards").into_iter().next()
        {
            cards.insert(0, first);
        }
        for card in &cards {
            let bold = format!("**{card}**");
            if own.as_ref().is_some_and(|text| !text.contains(&bold)) {
                problems.push(format!("{name} does not name {card}"));
            }
            for (other, text) in &bullets {
                if *other != name && text.as_ref().is_some_and(|text| text.contains(&bold)) {
                    problems.push(format!("{other} names {card} of {name}"));
                }
            }
        }
    }
    problems
}

/// Every card of the settings page is named in the manual's bullet of its section and in no
/// other.
pub fn settings_section_problems() -> Vec<String> {
    section_problems(&read(SETTINGS_SECTIONS), &read(MANUAL))
}

/// Every string written as `key: "..."` in `part`, in order. `key` is a whole word:
/// `placeholder-text: "` is no `text: "`.
fn key_strings(part: &str, key: &str) -> Vec<String> {
    let mark = format!("{key}: \"");
    part.match_indices(&mark)
        .filter(|&(at, _)| {
            !part[..at]
                .ends_with(|before: char| before.is_alphanumeric() || matches!(before, '-' | '_'))
        })
        .filter_map(|(at, _)| {
            part[at + mark.len()..]
                .split_once('"')
                .map(|(value, _)| value.to_owned())
        })
        .collect()
}

/// The string of the last `key: "..."` before `needle`.
fn string_before(source: &str, key: &str, needle: &str) -> Option<String> {
    key_strings(&source[..source.find(needle)?], key).pop()
}

/// The string of the first `key: "..."` behind `needle`.
fn string_after(source: &str, key: &str, needle: &str) -> Option<String> {
    let start = source.find(needle)? + needle.len();
    key_strings(&source[start..], key).into_iter().next()
}

/// The labels the settings page gives the login switch: the Windows one first.
fn login_switch_labels(source: &str) -> Vec<String> {
    source
        .split_once("state.set_autostart_label(")
        .and_then(|(_, rest)| rest.split_once(".into()"))
        .map_or("", |(choice, _)| choice)
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// What is wrong between the labels of the login switch and the bullet General of the manual.
fn login_switch_problems(source: &str, manual: &str) -> Vec<String> {
    let labels = login_switch_labels(source);
    if labels.len() != 2 {
        return vec![format!("{SETTINGS_PAGE}: not two labels of the login switch: {labels:?}")];
    }
    let bullet = settings_bullet(manual, "General").unwrap_or_default();
    labels
        .iter()
        .map(|label| format!("**{label}**"))
        .filter(|named| !bullet.contains(named.as_str()))
        .map(|named| format!("the bullet General lacks {named:?}"))
        .collect()
}

/// The manual names the address field, the tray item, the phone button and the login switch as
/// the window does, and no button the pairing dialog lacks.
pub fn window_name_problems() -> Vec<String> {
    let manual = collapsed(&read(MANUAL));
    let mut problems = login_switch_problems(&read(SETTINGS_PAGE), &read(MANUAL));
    let needle = "accessible-label: \"Address of the coordinator\"";
    match string_before(&read(ADD_COORDINATOR), "text", needle) {
        Some(label) => {
            let named = format!("**{label}**");
            if !manual.contains(&named) {
                problems.push(format!("the manual lacks {named:?}"));
            }
        }
        None => problems.push(format!("{ADD_COORDINATOR}: no label of the address field")),
    }
    match string_after(&read(TRAY), "title", "Menu {") {
        Some(title) => {
            let named = format!("The tray menu has **{title}**, the status");
            if !manual.contains(&named) {
                problems.push(format!("the manual lacks {named:?}"));
            }
        }
        None => problems.push(format!("{TRAY}: no first item of the tray menu")),
    }
    for wrong in [
        "**Address (host:port)**",
        "in the sidebar, or in the tray menu",
        "and **Confirm**",
    ] {
        if manual.contains(wrong) {
            problems.push(format!("the manual still says {wrong:?}"));
        }
    }
    let frame = read(FRAME);
    let button = "text: \"Connect a phone\"";
    match frame.split_once("// Top bar, banner and page.") {
        Some((sidebar, top_bar)) => {
            if !top_bar.contains(button) {
                problems.push(format!("{FRAME}: the top bar lacks {button:?}"));
            }
            if sidebar.contains(button) {
                problems.push(format!("{FRAME}: the sidebar has {button:?}"));
            }
        }
        None => problems.push(format!("{FRAME}: the top bar was not found")),
    }
    problems
}

/// The texts of the steps in `part` of a Slint file.
fn step_texts(part: &str) -> Vec<String> {
    part.split("Step { n: \"")
        .skip(1)
        .filter_map(|step| key_strings(step, "text").into_iter().next())
        .collect()
}

/// The steps the pairing dialog shows for another computer.
fn pairing_steps(dialog: &str) -> Vec<String> {
    let part = dialog
        .split_once("\"ON THE OTHER COMPUTER\"")
        .and_then(|(_, rest)| rest.split_once("// Right, paired."))
        .map_or("", |(part, _)| part);
    step_texts(part)
}

/// The steps of the pairing dialog lead to controls that Pleochroma Cut has, and the manual says
/// the same.
pub fn pairing_step_problems() -> Vec<String> {
    let steps = pairing_steps(&read(PAIR_DIALOG));
    let mut problems = Vec::new();
    if steps.len() == 3 {
        for (number, names) in [
            (2, ["File > Remote Rendering...", "Connect with a Pairing Link"]),
            (3, ["Review", "Pair"]),
        ] {
            if !names.iter().all(|name| steps[number - 1].contains(name)) {
                problems.push(format!("step {number} does not name {names:?}"));
            }
        }
    } else {
        problems.push(format!("the dialog does not show three steps: {steps:?}"));
    }
    let app = read(CUT_APP);
    for item in ["title: \"File\";", "title: \"Remote Rendering...\";"] {
        if !app.contains(item) {
            problems.push(format!("{CUT_APP} lacks {item:?}"));
        }
    }
    let remote = read(CUT_REMOTE_DIALOG) + &read(CUT_PAIRING_LINK);
    for name in ["\"Connect with a Pairing Link\"", "\"Review\"", "\"Pair\""] {
        if !remote.contains(name) {
            problems.push(format!("{CUT_REMOTE_DIALOG} lacks {name}"));
        }
    }
    let manual = collapsed(&read(MANUAL));
    let sentence = "open Pleochroma, choose **File > Remote Rendering...**, paste the link under **Connect with a Pairing Link**, choose **Review** and then **Pair** (Chapter 10).";
    if !manual.contains(sentence) {
        problems.push("the manual does not give the steps of the dialog".to_owned());
    }
    if manual.contains("Remote Coordinator \u{2192} Paste pairing link")
        || manual.contains("**Remote Coordinator \u{2192}")
    {
        problems.push("the manual names a menu Pleochroma Cut does not have".to_owned());
    }
    problems
}

#[test]
fn the_manual_lists_each_setting_under_its_section() {
    assert_eq!(settings_section_problems(), Vec::<String>::new());
}

#[test]
fn the_reader_of_the_settings_sections_sees_a_moved_and_a_missing_card() {
    let window = "export component RemoteAdminCards inherits V {\n Head { title: \"Remote administration\"; }\n Head { title: \"Activity\"; }\n}\nexport component NetworkSection inherits V {\n Head { title: \"Port\"; hint: \"x\"; }\n}\nexport component SecuritySection inherits V {\n RemoteAdminCards { }\n Head { title: \"Pairing\"; }\n}\nexport component PerformanceSection inherits V {\n Head { title: \"Jobs\"; }\n}\nexport component StorageSection inherits V {\n Head { title: \"Data folder\"; }\n}\nexport component AdvancedSection inherits V {\n Head {\n title: \"Backup\";\n }\n}\n";
    let right = "x\n- **Network.** **Port**.\n- **Security.** **Remote administration**,\n  **Pairing**.\n- **Performance.** **Jobs**.\n- **Storage.** **Data folder**.\n- **Advanced.** **Backup**.\n\n**Pairing** again.\n";
    assert_eq!(section_problems(window, right), [] as [String; 0]);
    let moved = right
        .replace("**Port**.", "**Port**, **Pairing**.")
        .replace(",\n  **Pairing**.", ".");
    assert_eq!(
        section_problems(window, &moved),
        [
            "Security does not name Pairing",
            "Network names Pairing of Security"
        ]
    );
    let cut = right.replace("- **Storage.** **Data folder**.\n", "");
    assert_eq!(
        section_problems(window, &cut),
        ["the manual has no bullet Storage"]
    );
    let bare = window.replace("title: \"Jobs\"", "x: 1");
    assert_eq!(
        section_problems(&bare, right),
        ["the settings page has no cards in PerformanceSection"]
    );
    assert_eq!(card_titles(window, "AdvancedSection"), ["Backup"]);
    assert_eq!(card_titles(window, "NoSection"), [] as [String; 0]);
    assert_eq!(
        settings_bullet(right, "Security").as_deref(),
        Some("- **Security.** **Remote administration**, **Pairing**.")
    );
    assert_eq!(
        settings_bullet(right, "Advanced").as_deref(),
        Some("- **Advanced.** **Backup**.")
    );
    assert_eq!(settings_bullet(right, "None"), None);
}

#[test]
fn the_manual_names_the_window_controls_as_drawn() {
    assert_eq!(window_name_problems(), Vec::<String>::new());
    assert_eq!(
        login_switch_labels(&read(SETTINGS_PAGE)),
        [
            "Start with Windows (in the tray)",
            "Start at login (in the tray where there is one)",
        ]
    );
}

#[test]
fn a_login_label_the_manual_lacks_is_a_problem() {
    let source = "state.set_autostart_label(if x { \"One\" } else { \"Two\" }.into());";
    let both = "x\n- **General.** **One**, **Two**.\n";
    assert_eq!(login_switch_problems(source, both), [] as [String; 0]);
    let one = "x\n- **General.** **Two**.\n\n**One** elsewhere.\n";
    assert_eq!(
        login_switch_problems(source, one),
        ["the bullet General lacks \"**One**\""]
    );
    assert_eq!(login_switch_problems("", both).len(), 1);
}

#[test]
fn a_label_is_read_as_a_whole_word_before_and_after_a_mark() {
    let text = "a { text: \"One\"; } b { text: \"Two\"; placeholder-text: \"Three\"; MARK; title: \"Four\"; title: \"Five\"; }";
    assert_eq!(
        string_before(text, "text", "MARK"),
        Some("Two".to_owned())
    );
    assert_eq!(string_before(text, "title", "MARK"), None);
    assert_eq!(string_before(text, "text", "NO MARK HERE"), None);
    assert_eq!(
        string_after(text, "title", "MARK"),
        Some("Four".to_owned())
    );
    assert_eq!(string_after(text, "text", "MARK"), None);
    assert_eq!(string_after(text, "title", "NO MARK HERE"), None);
}

#[test]
fn the_pairing_steps_lead_to_controls_of_pleochroma_cut() {
    assert_eq!(pairing_step_problems(), Vec::<String>::new());
    assert_eq!(
        pairing_steps(&read(PAIR_DIALOG)),
        [
            "Open Pleochroma on the other computer",
            "Choose File > Remote Rendering... and paste the link under Connect with a Pairing Link",
            "Choose Review, then Pair",
        ]
    );
}

/// The manual chapters, sorted by name.
fn manual_chapters() -> Vec<String> {
    let dir = workspace_dir().join("apps/pleochroma-cut/docs/manual");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        })
        .collect();
    names.sort();
    assert!(
        names.len() >= 10,
        "the manual lists only {} chapters",
        names.len()
    );
    names
}

/// The program version phrases in `text` ("since 0.12", "since version", "in 0.12.3",
/// "(version 0.12"); a bare measurement such as "0.12 mm" is not one.
fn version_phrases(text: &str) -> Vec<String> {
    let lower = collapsed(&text.to_lowercase());
    let mut found = Vec::new();
    for (lead, needs_number) in [("since ", true), ("in ", true), ("(version ", true)] {
        for (at, _) in lower.match_indices(lead) {
            let rest = &lower[at + lead.len()..];
            let is_version = match lead {
                "in " => dotted_version(rest, 2),
                "since " => dotted_version(rest, 1) || rest.starts_with("version"),
                _ => dotted_version(rest, 1),
            };
            if needs_number && is_version {
                found.push(rest.chars().take(14).collect());
            }
        }
    }
    found
}

/// Whether `rest` starts with `0.` and then `parts` dot-separated digit groups, e.g. 0.12.3.
fn dotted_version(rest: &str, parts: usize) -> bool {
    let Some(mut tail) = rest.strip_prefix("0.") else {
        return false;
    };
    for index in 0..parts {
        let digits = tail.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 {
            return false;
        }
        tail = &tail[digits..];
        if index + 1 < parts {
            match tail.strip_prefix('.') {
                Some(more) => tail = more,
                None => return false,
            }
        }
    }
    true
}

/// No manual chapter names a program version ("since 0.12.0", "since version ...").
pub fn manual_version_phrase_problems() -> Vec<String> {
    let mut problems = Vec::new();
    for name in manual_chapters() {
        let text = read(&format!("apps/pleochroma-cut/docs/manual/{name}"));
        for phrase in version_phrases(&text) {
            problems.push(format!("{name} names a program version: {phrase:?}"));
        }
    }
    problems
}

#[test]
fn program_version_phrases_are_found_but_measurements_are_not() {
    for text in [
        "Since 0.12.0 the window",
        "since\n0.9 it",
        "Since version 3",
        "fixed in 0.12.5.",
        "(version 0.12.5)",
    ] {
        assert_eq!(version_phrases(text).len(), 1, "{text:?}");
    }
    for text in [
        "a gap of 0.12 mm",
        "dispersion 0.058",
        "since 0 samples; in 0.5 steps",
        "stays in 0.12 of the width",
        "(version of the file)",
    ] {
        assert!(version_phrases(text).is_empty(), "{text:?}");
    }
}
