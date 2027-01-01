//! The doc facts test: what the README, the docs and the packaging files say is compared with
//! the code.
//!
//! Every fixed finding that was a wrong sentence (a flag, a default, a port, a file name, a
//! command example) is held here, so a document cannot drift from the program again. The checks:
//!
//! 1. every flag and command a document names exists in the program's flag table
//!    (`pleochroma_worker::cli::flag_table`, the list the parser enforces), every flag of the table
//!    is named in the README, and every help page names the flags of its command;
//! 2. every command example in a fenced block parses with the real parser;
//! 3. the facts table (`facts_table.rs`): each row is a sentence of a file and the value the code
//!    gives for it; a row whose sentence is not found fails;
//! 4. every relative link, heading anchor and repository path a document names exists;
//! 5. the packaging files run the program with flags and file names it has.

mod cli_checks;
mod facts;
mod facts_table;
mod gap_docs;
mod gap_sources;
mod job_memory;
mod keepalive;
mod links;
mod listeners;
mod other_texts;
mod packaging;
mod statements;
mod tree;

/// Fails with every problem listed, so one run shows all of them.
fn assert_none(what: &str, problems: &[String]) {
    assert!(
        problems.is_empty(),
        "{what}: {} problem(s)\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn docs_name_only_flags_the_command_line_has() {
    assert_none(
        "a document names a flag the program does not have",
        &cli_checks::unknown_flags(&tree::all_docs()),
    );
}

#[test]
fn docs_name_only_commands_the_command_line_has() {
    assert_none(
        "a document names a command the program does not have",
        &cli_checks::span_command_problems(&tree::all_docs()),
    );
}

#[test]
fn readme_names_every_flag_of_the_command_line() {
    assert_none(
        "the README leaves a flag out",
        &cli_checks::flags_missing_from_readme(&tree::read_doc("README.md")),
    );
}

#[test]
fn help_pages_name_every_flag_of_their_command() {
    assert_none(
        "a help page leaves a flag out",
        &cli_checks::flags_missing_from_help(),
    );
}

#[test]
fn flag_table_and_parser_agree() {
    assert_none(
        "the table and the parser differ",
        &cli_checks::table_vs_parser(),
    );
}

#[test]
fn command_examples_parse_with_the_real_parser() {
    let docs = tree::all_docs();
    assert_none(
        "a command example is wrong",
        &cli_checks::example_problems(&docs),
    );
    // The README has command examples; finding none would mean the scanner broke.
    let readme = tree::read_doc("README.md");
    let literal = cli_checks::examples(&readme)
        .iter()
        .filter(|example| !example.synopsis)
        .count();
    assert!(
        literal >= 10,
        "the README has only {literal} literal examples"
    );
}

#[test]
fn facts_table_matches_the_code() {
    let docs = tree::all_docs();
    let rows = facts_table::rows();
    assert!(
        rows.len() >= 40,
        "the facts table shrank to {} rows",
        rows.len()
    );
    let problems: Vec<String> = rows
        .iter()
        .filter_map(|fact| facts::check(fact, &docs))
        .collect();
    assert_none("a document states a fact the code does not have", &problems);
}

#[test]
fn texts_of_other_crates_and_the_manual_match_the_worker() {
    let docs = other_texts::docs();
    let problems: Vec<String> = other_texts::rows()
        .iter()
        .filter_map(|fact| facts::check(fact, &docs))
        .collect();
    assert_none(
        "a text outside the crate states a fact the code does not have",
        &problems,
    );
    assert_none(
        "the manual names a flag or command",
        &other_texts::manual_command_problems(),
    );
    assert_none(
        "the manual's issue-token line",
        &other_texts::issue_token_problems(),
    );
    assert_none(
        "the render computer dialog",
        &other_texts::render_dialog_problems(),
    );
    #[cfg(feature = "worker")]
    assert_none(
        "the remote administration settings",
        &other_texts::remote_settings_problems(),
    );
    assert_none(
        "the update check's timeout text",
        &other_texts::update_check_problems(),
    );
    assert_none(
        "the GPU driver module's text",
        &other_texts::gpu_driver_problems(),
    );
    assert_none(
        "the worker's RADV workaround comments",
        &other_texts::main_rs_radv_problems(),
    );
    assert_none(
        "a program version in the manual",
        &other_texts::manual_version_phrase_problems(),
    );
    assert_none(
        "a setting of the coordinator window",
        &other_texts::settings_section_problems(),
    );
    assert_none(
        "a control of the coordinator window",
        &other_texts::window_name_problems(),
    );
    assert_none(
        "the steps of the pairing dialog",
        &other_texts::pairing_step_problems(),
    );
}

#[test]
fn the_keepalive_doc_states_the_detection_time_the_constants_give() {
    assert_none(
        "the keepalive doc of serve/socket.rs",
        &keepalive::keepalive_problems(&keepalive::socket_source()),
    );
    assert_none(
        "a wrong keepalive sentence is back",
        &keepalive::gone_sentence_problems(),
    );
}

#[test]
fn a_row_that_finds_nothing_fails() {
    let doc = tree::Doc {
        rel: "README.md".to_owned(),
        path: tree::worker_dir().join("README.md"),
        text: "The limit is 64 connections,\nand the port is 7878.".to_owned(),
    };
    let docs = [doc];
    let ok = facts::row(
        "README.md",
        "The limit is {} connections",
        vec![facts::val(&64)],
    );
    assert!(facts::check(&ok, &docs).is_none());
    let wrapped = facts::row(
        "README.md",
        "connections, and the port is {}.",
        vec![facts::val(&7878)],
    );
    assert!(facts::check(&wrapped, &docs).is_none(), "white space wraps");
    let wrong = facts::row(
        "README.md",
        "The limit is {} connections",
        vec![facts::val(&65)],
    );
    assert!(facts::check(&wrong, &docs).is_some_and(|text| text.contains("the doc says")));
    let missing = facts::row("README.md", "No such sentence {}", vec![facts::val(&1)]);
    assert!(facts::check(&missing, &docs).is_some_and(|text| text.contains("no sentence")));
    let no_file = facts::row("docs/none.md", "The limit is {}", vec![facts::val(&64)]);
    assert!(facts::check(&no_file, &docs).is_some());
}

#[test]
fn feature_and_program_names_match_the_manifest() {
    assert_none(
        "the README and Cargo.toml differ",
        &links::manifest_problems(&tree::read_doc("README.md")),
    );
}

#[test]
fn environment_variables_in_docs_exist_in_the_source() {
    assert_none(
        "a document names an environment variable nothing reads",
        &links::env_problems(&tree::all_docs()),
    );
}

#[test]
fn relative_links_and_anchors_resolve() {
    assert_none(
        "a link leads nowhere",
        &links::link_problems(&tree::all_docs()),
    );
}

#[test]
fn file_paths_named_in_docs_exist() {
    assert_none(
        "a document names a missing path",
        &links::path_problems(&tree::all_docs()),
    );
}

#[test]
fn docs_state_the_default_build_and_the_library_only_build() {
    assert_none("the build statements", &statements::build_statements());
}

#[test]
fn the_gpu_is_documented_as_on_by_default() {
    assert_none("the GPU default", &statements::gpu_default_statements());
}

#[test]
fn a_live_view_is_documented_as_taking_every_idle_worker() {
    assert_none("the live view route", &statements::live_view_statements());
}

#[test]
fn the_readme_testing_pointer_and_reference_section_lead_to_their_documents() {
    assert_none(
        "the Testing section",
        &statements::testing_section_statements(),
    );
}

#[test]
fn bind_flags_are_documented_as_ip_and_port() {
    assert_none("a bind flag value", &listeners::all_problems());
}

#[test]
fn the_config_flag_is_documented_as_the_start_values_of_serve() {
    assert_none("the --config flag", &statements::config_flag_statements());
}

#[test]
fn help_and_readme_say_which_stream_carries_the_log() {
    assert_none(
        "the log stream text",
        &statements::output_stream_statements(),
    );
}

#[test]
fn every_document_names_all_reserved_certificate_prefixes() {
    assert_none(
        "the reserved prefixes",
        &statements::reserved_prefix_statements(),
    );
}

#[test]
fn the_readme_quotes_the_logged_allowlist_refusal() {
    assert_none("the refusal text", &statements::refusal_text_statements());
}

/// NC-reply-families: the security document's mDNS `v` value names `PROTOCOL_VERSION` (or
/// carries its current number), so a protocol bump cannot leave it stale.
#[test]
fn the_mdns_version_value_follows_the_protocol_version() {
    assert_none("the mDNS version", &statements::mdns_version_statements());
}

#[test]
fn the_platform_module_refuses_unsupported_targets() {
    assert_none("the platform module", &statements::platform_statements());
}

#[test]
fn service_files_carry_restart_limits_and_the_nvidia_note() {
    assert_none("the service files", &statements::packaging_statements());
}

#[cfg(feature = "worker")]
#[test]
fn the_readme_scene_example_sets_only_scene_fields() {
    assert_none("the scene example", &statements::scene_example_problems());
}

#[test]
fn readme_and_documents_say_what_the_corrected_sentences_say() {
    assert_none("a corrected document sentence", &gap_docs::all_problems());
}

#[test]
fn the_platform_module_doc_names_its_five_services_and_the_three_targets() {
    assert_none(
        "the platform module doc",
        &gap_sources::problems(gap_sources::PLATFORM),
    );
}

#[test]
fn the_coordinator_module_docs_describe_the_modules_and_the_floor_as_they_are() {
    assert_none(
        "the coordinator docs",
        &gap_sources::problems(gap_sources::COORDINATOR),
    );
}

#[test]
fn the_serve_docs_name_the_scoped_thread_and_drop_the_stale_comments() {
    assert_none(
        "the serve docs",
        &gap_sources::problems(gap_sources::SERVE_DOCS),
    );
}

#[test]
fn the_serve_test_modules_are_listed_and_name_no_protocol_number() {
    assert_none(
        "the serve test modules",
        &gap_sources::serve_tests_problems(),
    );
}

#[test]
fn the_emitter_docs_say_what_the_code_does() {
    assert_none(
        "the emitter docs",
        &gap_sources::problems(gap_sources::EMITTER),
    );
}

#[test]
fn the_certificate_and_enrollment_docs_describe_the_four_roles_and_the_write_order() {
    assert_none(
        "the certificate docs",
        &gap_sources::problems(gap_sources::CERTIFICATES),
    );
}

#[test]
fn the_render_core_docs_name_the_entries_that_exist() {
    assert_none(
        "the render core docs",
        &gap_sources::problems(gap_sources::RENDER_CORE),
    );
}

#[test]
fn the_window_docs_name_what_is_wiped_and_no_hook_that_does_not_exist() {
    assert_none(
        "the window docs",
        &gap_sources::problems(gap_sources::WINDOW),
    );
}

#[test]
fn the_job_and_asset_docs_name_the_checkpoint_and_keep_the_corrected_sentences() {
    assert_none(
        "the job and asset docs",
        &gap_sources::problems(gap_sources::JOBS),
    );
}

/// The module docs of the program and of its console twin describe how Ctrl-C reaches
/// the program: it attaches to the console itself.
#[test]
fn the_program_and_the_twin_document_the_console_handling() {
    let program = tree::read_doc("src/main.rs").text;
    let twin = std::fs::read_to_string(
        tree::workspace_dir().join("apps/pleochroma-worker-console/src/main.rs"),
    )
    .expect("the twin's source");
    for (name, text) in [("src/main.rs", program), ("the twin", twin)] {
        assert!(
            text.contains("`AttachConsole(ATTACH_PARENT_PROCESS)"),
            "{name} does not name the attach"
        );
        assert!(
            !text.contains("through the shared console"),
            "{name} claims the console is shared from the start"
        );
    }
}

/// The reference beside the README keeps its fact rows, and every link of every
/// document resolves.
#[test]
fn the_moved_reference_keeps_its_fact_rows_and_links() {
    let docs = tree::all_docs();
    let moved: Vec<_> = facts_table::rows()
        .iter()
        .filter(|fact| fact.file == "docs/protocol.md")
        .map(|fact| facts::check(fact, &docs))
        .collect();
    assert!(moved.len() >= 4, "only {} rows moved", moved.len());
    assert_eq!(
        moved.into_iter().flatten().collect::<Vec<_>>(),
        [] as [String; 0]
    );
    assert_none("a link leads nowhere", &links::link_problems(&docs));
}

/// No document names a flag or a subcommand the program does not have.
#[test]
fn docs_name_no_flag_or_command_the_program_lacks() {
    docs_name_only_flags_the_command_line_has();
    docs_name_only_commands_the_command_line_has();
}

/// Every stated value, environment variable, feature and program name is
/// the one the code and the manifest give.
#[test]
fn docs_state_the_values_and_names_of_the_code() {
    facts_table_matches_the_code();
    environment_variables_in_docs_exist_in_the_source();
    feature_and_program_names_match_the_manifest();
}

/// Every relative link and every file path a document names exists.
#[test]
fn docs_name_only_links_and_paths_that_exist() {
    relative_links_and_anchors_resolve();
    file_paths_named_in_docs_exist();
}

#[test]
fn packaging_files_pass_flags_and_paths_the_program_has() {
    let docs = tree::all_docs();
    assert_none(
        "a service file runs the program wrongly",
        &packaging::service_problems(&docs),
    );
}
