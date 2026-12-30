/*
 * Process-level CLI suite: every case spawns the built binary in a temp
 * project and asserts stdout, stderr and the exit code.
 */

mod common;

use std::process::{Command, Output};

use common::TempDirectory;

fn with_project(name: &str, files: &[(&str, &[&str])]) -> TempDirectory {
    let project = TempDirectory::create(&format!("flashtrace-cli-{name}"));
    for (file, lines) in files {
        std::fs::write(project.path().join(file), lines.join("\n") + "\n").unwrap();
    }
    project
}

fn run(project: &TempDirectory, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flashtrace"))
        .args(args)
        .current_dir(project.path())
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn clean_project_exit_0_and_final_ok() {
    // given
    let project = with_project(
        "clean",
        &[
            (
                "spec.md",
                &["# Login", "`req:login#1`", "", "Needs: impl:login#1"],
            ),
            ("login.ts", &["// [impl:login#1]"]),
        ],
    );

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(0));
    assert!(stdout(&result).trim_end().ends_with("ok"));
    assert!(!stdout(&result).contains("not ok"));
}

#[test]
fn defective_project_exit_1_defect_listed_final_not_ok() {
    // given
    let project = with_project(
        "defective",
        &[("spec.md", &["`req:login#1`", "", "Needs: impl:missing#1"])],
    );

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(1));
    assert!(stdout(&result).contains("uncovered: needs impl:missing#1"));
    assert!(stdout(&result).trim_end().ends_with("not ok"));
}

#[test]
fn parse_problems_alone_make_the_run_fail() {
    // given
    let project = with_project("problems", &[("orphan.ts", &["// [>>utest:a#1]"])]);

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(1));
    assert!(stdout(&result).contains("no preceding item tag"));
}

#[test]
fn unknown_option_exit_2_with_message_on_stderr() {
    // given
    let project = with_project("unknown-option", &[]);

    // when
    let result = run(&project, &["--frobnicate"]);

    // then
    assert_eq!(result.status.code(), Some(2));
    assert!(stderr(&result).contains("unknown option"));
}

#[test]
fn a_path_with_a_leading_dash_is_scanned_after_a_double_dash() {
    // given
    let project = with_project("double-dash", &[("-spec.md", &["`req:login#1`"])]);

    // when
    let result = run(&project, &["--", "-spec.md"]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stderr(&result));
    assert!(stdout(&result).contains("items       1"));
}

#[test]
fn version_prints_the_crate_version_and_exits_0() {
    // given
    let project = with_project("version", &[]);

    for flag in ["--version", "-V"] {
        // when
        let result = run(&project, &[flag]);

        // then
        assert_eq!(result.status.code(), Some(0), "{}", stderr(&result));
        assert_eq!(stdout(&result).trim_end(), env!("CARGO_PKG_VERSION"));
    }
}

#[test]
fn help_prints_usage_and_exits_0() {
    // given
    let project = with_project("help", &[]);

    for flag in ["--help", "-h"] {
        // when
        let result = run(&project, &[flag]);

        // then
        assert_eq!(result.status.code(), Some(0));
        assert!(stdout(&result).starts_with("Usage: flashtrace"));
        assert!(
            stdout(&result)
                .contains("Exit codes: 0 clean, 1 defects or problems found, 2 usage error")
        );
    }
}

#[test]
fn non_existent_input_path_exit_2() {
    // given
    let project = with_project("missing-path", &[]);

    // when
    let result = run(&project, &["does-not-exist"]);

    // then
    assert_eq!(result.status.code(), Some(2));
    assert!(stderr(&result).contains("does not exist"));
}

const TAGS_SPEC: &[&str] = &["# A", "`req:a#1`", "", "Tags: Auth", "", "# B", "`req:b#1`"];

#[test]
fn tags_filters_markdown_items_and_underscore_readmits_untagged_ones() {
    // given
    let project = with_project("tags", &[("spec.md", TAGS_SPEC)]);
    let cases = [
        (vec!["-t", "Auth"], "items       1"),
        (vec!["-t", "Auth,_"], "items       2"),
        (vec!["--tags=Auth"], "items       1"),
        (vec!["--tags=Auth,_"], "items       2"),
        (vec!["--tags", "Auth , _"], "items       2"),
        (vec!["--tags=Auth , _"], "items       2"),
        (vec!["--tags=Auth,,_,"], "items       2"),
    ];

    for (args, expected_items) in cases {
        // when
        let result = run(&project, &args);

        // then
        assert_eq!(
            result.status.code(),
            Some(0),
            "{args:?}: {}",
            stderr(&result)
        );
        assert!(
            stdout(&result).contains(expected_items),
            "{args:?}: {}",
            stdout(&result)
        );
    }
}

#[test]
fn tags_split_at_the_first_equals_only_keeping_equals_in_the_value() {
    // given
    let project = with_project(
        "tags-equals",
        &[(
            "spec.md",
            &["# A", "`req:a#1`", "", "Tags: a=b", "", "# B", "`req:b#1`"],
        )],
    );

    // when
    let result = run(&project, &["--tags=a=b"]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stderr(&result));
    assert!(stdout(&result).contains("items       1"));
}

#[test]
fn selecting_the_tag_filter_twice_is_a_usage_error_with_empty_stdout() {
    // given
    let project = with_project("tags-twice", &[("spec.md", TAGS_SPEC)]);
    // differing, agreeing and mixed spellings alike: one rule
    let cases = [
        (vec!["-t", "Auth", "-t", "Other"], "-t"),
        (vec!["--tags", "Auth", "--tags", "Other"], "--tags"),
        (vec!["--tags=Auth", "--tags=Other"], "--tags"),
        (vec!["-t", "Auth", "--tags=Auth"], "-t"),
        (vec!["--tags", "Auth", "-t", "Other"], "--tags"),
    ];

    for (args, blamed) in cases {
        // when
        let result = run(&project, &args);

        // then
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert_eq!(stdout(&result), "", "{args:?}");
        assert!(
            stderr(&result).contains(&format!("the tag filter is already selected by {blamed}")),
            "{args:?}: {}",
            stderr(&result)
        );
    }
}

const CLEAN_LOGIN_PROJECT: &[(&str, &[&str])] = &[
    (
        "spec.md",
        &["# Login", "`req:login#1`", "", "Needs: impl:login#1"],
    ),
    ("login.ts", &["// [impl:login#1]"]),
];

#[test]
fn the_default_report_omits_clean_items() {
    // given
    let project = with_project("verbose-default", CLEAN_LOGIN_PROJECT);

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(0));
    assert!(!stdout(&result).contains("req:login#1"));
}

#[test]
fn verbose_lists_clean_items_with_needs_and_wanted_by_edges() {
    // given
    let project = with_project("verbose", CLEAN_LOGIN_PROJECT);

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result);
    assert!(text.contains("\u{2714} req:login#1 \"Login\"  spec.md:2  [deep-covered]"));
    assert!(text.contains("needs impl:login#1  \u{2714} login.ts:1"));
    assert!(text.contains("wanted by req:login#1  spec.md:2"));
    assert!(text.trim_end().ends_with("ok"));
}

#[test]
fn verbose_resolves_a_wildcard_need_and_shows_every_matched_revision() {
    // given
    let project = with_project(
        "verbose-wildcard",
        &[
            ("spec.md", &["`req:login#1`", "", "Needs: impl:login#2.x"]),
            ("login.ts", &["// [impl:login#2.4]", "// [impl:login#2.5]"]),
        ],
    );

    // when
    let result = run(&project, &["--verbose"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result);
    assert!(text.contains("needs impl:login#2.x (\u{2192} impl:login#2.4)  \u{2714} login.ts:1"));
    assert!(text.contains("needs impl:login#2.x (\u{2192} impl:login#2.5)  \u{2714} login.ts:2"));
}

// req:a is ok through req:b, whose own need is missing
const SHALLOW_CHAIN_SPEC: &[&str] = &[
    "`req:a#1`",
    "",
    "Needs: req:b#1",
    "",
    "`req:b#1`",
    "",
    "Needs: impl:missing#1",
];

#[test]
fn verbose_honors_the_tag_filter_leaving_filtered_out_items_absent() {
    // given
    let project = with_project(
        "verbose-tags",
        &[
            (
                "spec.md",
                &[
                    "# A",
                    "`req:a#1`",
                    "",
                    "Needs: impl:a#1",
                    "Tags: Auth",
                    "",
                    "# B",
                    "`req:b#1`",
                    "",
                    "Needs: impl:a#1",
                    "Tags: Other",
                ],
            ),
            ("a.ts", &["// [impl:a#1]"]),
        ],
    );

    // when
    let result = run(&project, &["-v", "-t", "Auth"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result);
    assert!(text.contains("\u{2714} req:a#1 \"A\"  spec.md:2  [deep-covered]"));
    assert!(text.contains("needs impl:a#1  \u{2714} a.ts:1"));
    assert!(!text.contains("req:b#1"), "{text}");
    // req:a and impl:a; req:b is filtered out
    assert!(
        text.contains("items       2  (1 from specs, 1 from code)"),
        "{text}"
    );
}

#[test]
fn verbose_renders_a_forwarding_source_as_an_arrow_edge_to_its_target() {
    // given
    let project = with_project(
        "verbose-forwarding",
        &[(
            "spec.md",
            &[
                "`req:login#1`",
                "",
                "`[req:login#1 --> dsn:auth#2]`",
                "",
                "`dsn:auth#2`",
            ],
        )],
    );

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result);
    assert!(text.contains("\u{2714} req:login#1  spec.md:1  [deep-covered]"));
    assert!(text.contains("\u{2192} dsn:auth#2  \u{2714} spec.md:5"));
}

#[test]
fn verbose_marks_a_forwarding_to_a_nonexistent_target_as_missing() {
    // given
    let project = with_project(
        "verbose-forwarding-missing",
        &[("spec.md", &["`req:a#1`", "", "`[req:a#1 --> dsn:gone#1]`"])],
    );

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let text = stdout(&result);
    assert!(text.contains("\u{2718} req:a#1  spec.md:1  [defective]"));
    assert!(text.contains("\u{2192} dsn:gone#1  \u{2718} missing"));
    assert!(text.contains("uncovered: forwards to dsn:gone#1"));
}

#[test]
fn verbose_shows_a_forwarding_edge_with_the_target_s_own_status_mark() {
    // given
    // dsn:auth#2 exists but is itself shallow (its need is defective), so the
    // source is shallow and its arrow edge shows ~, not a bare check mark
    let project = with_project(
        "verbose-forwarding-shallow",
        &[(
            "spec.md",
            &[
                "`req:login#1`",
                "",
                "`[req:login#1 --> dsn:auth#2]`",
                "",
                "`dsn:auth#2`",
                "",
                "Needs: dsn:auth#3",
                "",
                "`dsn:auth#3`",
                "",
                "Needs: impl:missing#1",
            ],
        )],
    );

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let text = stdout(&result);
    assert!(text.contains("~ req:login#1  spec.md:1  [shallow-covered]"));
    assert!(text.contains("\u{2192} dsn:auth#2  ~ spec.md:5"));
}

#[test]
fn verbose_shows_a_code_item_s_need_on_a_markdown_target_as_wanted_by() {
    // given
    let project = with_project(
        "verbose-code-need",
        &[
            (
                "spec.md",
                &["`req:top#1`", "", "Needs: impl:a#1", "", "`dsn:spec#1`"],
            ),
            ("login.ts", &["// [impl:a#1]", "// [>>dsn:spec#1]"]),
        ],
    );

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    assert!(stdout(&result).contains(
        "\u{2714} dsn:spec#1  spec.md:5  [deep-covered]\n    wanted by impl:a#1  login.ts:1"
    ));
}

#[test]
fn verbose_lists_covers_edges_valid_or_missing() {
    // given
    let project = with_project(
        "verbose-covers",
        &[
            (
                "spec.md",
                &[
                    "`req:parent#1`",
                    "",
                    "Needs: req:child#1",
                    "",
                    "`req:child#1`",
                    "",
                    "Needs: impl:c#1",
                    "Covers: req:parent#1, req:gone#1",
                ],
            ),
            ("c.ts", &["// [impl:c#1]"]),
        ],
    );

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let text = stdout(&result);
    assert!(text.contains("covers req:parent#1  \u{2714} spec.md:1"));
    assert!(text.contains("covers req:gone#1  \u{2718} missing"));
    assert!(text.contains("orphaned: covers req:gone#1"));
}

#[test]
fn verbose_lists_a_forwarding_source_s_own_covers_alongside_its_arrow_edge() {
    // given
    // forwarding excuses the source's needs but not its Covers, which stay
    // checked and still appear as edges in the verbose report
    let project = with_project(
        "verbose-forwarding-covers",
        &[(
            "spec.md",
            &[
                "`req:base#1`",
                "",
                "Needs: req:src#1",
                "",
                "`req:src#1`",
                "",
                "Covers: req:base#1",
                "",
                "`[req:src#1 --> dsn:tgt#1]`",
                "",
                "`dsn:tgt#1`",
            ],
        )],
    );

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result);
    assert!(text.contains("\u{2192} dsn:tgt#1  \u{2714} spec.md:11"));
    assert!(text.contains("covers req:base#1  \u{2714} spec.md:1"));
}

#[test]
fn verbose_marks_an_item_with_a_defective_downstream_chain_as_shallow_covered() {
    // given
    let project = with_project("verbose-shallow", &[("spec.md", SHALLOW_CHAIN_SPEC)]);

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let text = stdout(&result);
    assert!(text.contains("~ req:a#1  spec.md:1  [shallow-covered]"));
    // the need edge carries a's obligation, so it shows b's own (defective)
    // mark - the broken chain is diagnosable without scanning the whole report
    assert!(text.contains("needs req:b#1  \u{2718} spec.md:5"));
    assert!(text.contains("\u{2718} req:b#1  spec.md:5  [defective]"));
}

#[test]
fn the_summary_splits_the_ok_count_into_deep_and_shallow_covered_items() {
    // given
    let project = with_project("summary-split", &[("spec.md", SHALLOW_CHAIN_SPEC)]);

    // when
    let result = run(&project, &[]);

    // then
    assert!(stdout(&result).contains("ok          1  (0 deep-covered, 1 only shallow-covered)"));
}

#[test]
fn the_summary_omits_the_coverage_breakdown_when_no_item_is_shallow_covered() {
    // given
    let project = with_project("summary-plain", &[("spec.md", &["`req:a#1`"])]);

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result);
    assert!(text.contains("ok          1\n"), "{text}");
    assert!(!text.contains("deep-covered"), "{text}");
}

#[test]
fn verbose_still_renders_parse_problems() {
    // given
    let project = with_project("verbose-problems", &[("orphan.ts", &["// [>>utest:a#1]"])]);

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let text = stdout(&result);
    let problem = text
        .lines()
        .find(|line| line.contains("no preceding item tag"))
        .expect("the parse problem is rendered");
    assert!(problem.trim_start().starts_with('\u{26A0}'), "{problem}");
    assert!(text.contains("problems    1\n"), "{text}");
}

#[test]
fn verbose_keeps_defect_details_and_the_exit_code_of_a_defective_run() {
    // given
    let project = with_project(
        "verbose-defective",
        &[("spec.md", &["`req:login#1`", "", "Needs: impl:missing#1"])],
    );

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let text = stdout(&result);
    assert!(text.contains("\u{2718} req:login#1  spec.md:1  [defective]"));
    assert!(text.contains("needs impl:missing#1  \u{2718} missing"));
    assert!(text.contains("uncovered: needs impl:missing#1"));
    assert!(text.trim_end().ends_with("not ok"));
}

#[test]
fn verbose_groups_items_by_file_then_line_with_a_blank_line_between_files() {
    // given
    let project = with_project(
        "verbose-groups",
        &[
            ("a.md", &["`req:one#1`", "", "", "", "`req:two#1`"]),
            ("b.md", &["`req:three#1`"]),
        ],
    );

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result);
    let one = text.find("req:one#1").unwrap();
    let two = text.find("req:two#1").unwrap();
    let three = text.find("req:three#1").unwrap();
    assert!(one < two && two < three, "{text}");
    assert!(text.contains("req:two#1  a.md:5  [deep-covered]\n\n\u{2714} req:three#1"));
}

// a working directory `m` beside a directory `z`: by absolute path m/m.md comes
// first, by the documented relative path ../z/z.md does
fn with_input_outside_the_working_directory(name: &str, inside: &str, outside: &str) -> Project {
    let project = with_project(name, &[]);
    write_project_file(&project, "m/m.md", inside);
    write_project_file(&project, "z/z.md", outside);
    project
}

fn run_inside_and_outside(project: &Project, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flashtrace"))
        .args(options)
        .args([".", "../z"])
        .current_dir(project.0.join("m"))
        .output()
        .unwrap()
}

#[test]
fn the_default_report_orders_files_by_their_relative_path() {
    // given
    let project = with_input_outside_the_working_directory(
        "relative-order-default",
        "`req:inside#1`\n\nNeeds: impl:missing#1\n\n[req:gone-inside#1 --> req:inside#1]\n",
        "`req:outside#1`\n\nNeeds: impl:missing#1\n\n[req:gone-outside#1 --> req:outside#1]\n",
    );

    // when
    let result = run_inside_and_outside(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let text = stdout(&result).replace('\\', "/");
    let positions = [
        "req:outside#1  ../z/z.md:1",
        "req:inside#1  m.md:1",
        "  ../z/z.md:5",
        "  m.md:5",
    ]
    .map(|expected| text.find(expected).expect(expected));
    assert!(positions.is_sorted(), "{text}");
}

#[test]
fn verbose_orders_files_by_their_relative_path() {
    // given
    let project = with_input_outside_the_working_directory(
        "relative-order-verbose",
        "`req:inside#1`\n",
        "`req:outside#1`\n",
    );

    // when
    let result = run_inside_and_outside(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result).replace('\\', "/");
    assert!(
        text.starts_with(
            "\u{2714} req:outside#1  ../z/z.md:1  [deep-covered]\n\n\
             \u{2714} req:inside#1  m.md:1  [deep-covered]\n"
        ),
        "{text}"
    );
}

#[test]
fn the_effective_one_of_duplicate_forwardings_is_the_first_by_relative_path() {
    // given
    let project = with_input_outside_the_working_directory(
        "relative-order-forwarding",
        "`req:source#1`\n\n`req:inside#1`\n\n[req:source#1 --> req:inside#1]\n",
        "`req:outside#1`\n\n[req:source#1 --> req:outside#1]\n",
    );

    // when
    let result = run_inside_and_outside(&project, &["--json"]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let forwards: Vec<(&str, bool)> = report["forwards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|forward| {
            (
                forward["to"].as_str().unwrap(),
                forward["effective"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(forwards, [("req:outside#1", true), ("req:inside#1", false)]);
}

#[test]
fn the_text_report_orders_problems_by_relative_path_then_line() {
    // given
    // the table problem is found before the heading above it, and a missing
    // forwarding source only after every file is parsed
    let project = with_input_outside_the_working_directory(
        "relative-order-problems",
        "`req:heading#1`\n===\n\n| Name |\n| --- |\n| `req:cell#1` |\n",
        "[req:gone#1 --> req:missing#1]\n",
    );

    // when
    let result = run_inside_and_outside(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let text = stdout(&result).replace('\\', "/");
    let locations: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with('\u{26a0}'))
        .map(|line| line.rsplit("  ").next().unwrap())
        .collect();
    assert_eq!(locations, ["../z/z.md:1", "m.md:1", "m.md:6"], "{text}");
}

// `/` sorts before `A`, the Windows separator `\` after it
#[test]
fn verbose_orders_files_as_if_separated_by_forward_slashes() {
    // given
    let project = with_project("separator-order", &[]);
    write_project_file(&project, "docs/x.md", "`req:nested#1`\n");
    write_project_file(&project, "docsA/y.md", "`req:sibling#1`\n");

    // when
    let result = run(&project, &["-v"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    let text = stdout(&result);
    let nested = text.find("req:nested#1").unwrap();
    let sibling = text.find("req:sibling#1").unwrap();
    assert!(nested < sibling, "{text}");
}

#[test]
fn git_ignored_files_are_excluded_outside_a_repository() {
    // given
    let project = with_project(
        "gitignore",
        &[
            (".gitignore", &["ignored.md"]),
            ("tracked.md", &["`req:good#1`"]),
            ("ignored.md", &["`req:bad#1`", "", "Needs: impl:missing#1"]),
        ],
    );

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stdout(&result));
    assert!(!stdout(&result).contains("req:bad#1"));
}

#[test]
fn files_known_by_their_exact_name_are_scanned_with_their_grammar() {
    // given
    let project = with_project(
        "exact-names",
        &[
            (
                "spec.md",
                &["`req:build#1`", "", "Needs: impl:image#1, impl:pipeline#1"],
            ),
            ("Dockerfile", &["FROM alpine", "# [impl:image#1]"]),
            ("Jenkinsfile", &["// [impl:pipeline#1]"]),
        ],
    );

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stdout(&result));
}

#[test]
fn a_known_name_with_a_suffix_is_read_by_its_extension_only() {
    // given
    let project = with_project(
        "suffixed-names",
        &[
            ("spec.md", &["`req:script#1`", "", "Needs: impl:script#1"]),
            (
                "Dockerfile.js",
                &["// [impl:script#1]", "# [impl:read-as-dockerfile#1]"],
            ),
            ("Dockerfile.dev", &["# [impl:never-scanned#1]"]),
            ("Gemfile.lock", &["# [impl:never-scanned-either#1]"]),
        ],
    );

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stdout(&result));
}

#[test]
fn only_documented_spellings_of_a_known_name_are_scanned() {
    // given
    let project = with_project(
        "documented-spellings",
        &[
            (
                "spec.md",
                &["`req:build#1`", "", "Needs: impl:make#1, impl:just#1"],
            ),
            ("makefile", &["# [impl:make#1]"]),
            ("JUSTFILE", &["# [impl:just#1]"]),
            ("dockerfile", &["# [impl:image#1]"]),
        ],
    );

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stdout(&result));
    assert!(!stdout(&result).contains("impl:image#1"));
}

#[test]
fn an_explicit_dockerfile_argument_is_accepted() {
    // given
    let project = with_project(
        "dockerfile-argument",
        &[("Dockerfile", &["# [impl:image#1]"])],
    );

    // when
    let result = run(&project, &["Dockerfile"]);

    // then
    assert_eq!(result.status.code(), Some(1), "{}", stderr(&result));
    assert!(stdout(&result).contains("unwanted: no item needs impl:image#1"));
}

const JSON_SPEC: &[&str] = &[
    "# Login",
    "`req:login#1`",
    "",
    "Needs: impl:login#1",
    "",
    "`req:legacy#1`",
    "",
    "`[req:legacy#1 --> req:login#1]`",
];

#[test]
fn json_prints_the_document_and_keeps_the_exit_code() {
    // given
    let project = with_project(
        "json",
        &[("spec.md", JSON_SPEC), ("login.ts", &["// [impl:login#1]"])],
    );

    // when
    let result = run(&project, &["--json"]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stderr(&result));
    assert_eq!(stderr(&result), "");
    let text = stdout(&result);
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(document["ok"], serde_json::Value::Bool(true));
    assert_eq!(document["flashtrace"], env!("CARGO_PKG_VERSION"));
    assert!(text.ends_with("}\n")); // single trailing newline
    let items = document["items"].as_array().unwrap();
    assert!(items.iter().any(|item| item["id"] == "req:login#1"));
    for item in items {
        assert!(item.get("wantedBy").is_some());
    }
    let forwards: Vec<_> = document["forwards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|forward| {
            (
                forward["from"].clone(),
                forward["to"].clone(),
                forward["effective"].clone(),
            )
        })
        .collect();
    assert_eq!(
        forwards,
        [(
            "req:legacy#1".into(),
            "req:login#1".into(),
            serde_json::Value::Bool(true)
        )]
    );
}

#[test]
fn json_honors_the_tag_filter() {
    // given
    let project = with_project("json-tags", &[("spec.md", TAGS_SPEC)]);

    // when
    let result = run(&project, &["--json", "-t", "Auth"]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stderr(&result));
    let document: serde_json::Value = serde_json::from_str(&stdout(&result)).unwrap();
    assert_eq!(document["summary"]["items"], 1);
    let items = document["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], "req:a#1");
}

#[test]
fn json_on_a_defective_project_exits_1_with_ok_false() {
    // given
    let project = with_project(
        "json-defective",
        &[("spec.md", &["`req:login#1`", "", "Needs: impl:missing#1"])],
    );

    // when
    let result = run(&project, &["--json"]);

    // then
    assert_eq!(result.status.code(), Some(1));
    let document: serde_json::Value = serde_json::from_str(&stdout(&result)).unwrap();
    assert_eq!(document["ok"], serde_json::Value::Bool(false));
    assert_eq!(document["summary"]["defectiveItems"], 1);
}

fn json_report(output: &Output) -> serde_json::Value {
    serde_json::from_str(&stdout(output)).unwrap()
}

fn item_at<'a>(
    report: &'a serde_json::Value,
    id: &str,
    file: &str,
    line: u64,
) -> &'a serde_json::Value {
    json_entry_at(&report["items"], ("id", id), (file, line))
}

fn forward_at<'a>(
    report: &'a serde_json::Value,
    from: &str,
    file: &str,
    line: u64,
) -> &'a serde_json::Value {
    json_entry_at(&report["forwards"], ("from", from), (file, line))
}

// The entry with the given ID or source ID that is located at file:line, so
// that no assertion depends on an array offset.
fn json_entry_at<'a>(
    entries: &'a serde_json::Value,
    (key, id): (&str, &str),
    (file, line): (&str, u64),
) -> &'a serde_json::Value {
    entries
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| {
            entry[key] == id
                && entry["location"]["file"] == file
                && entry["location"]["line"] == line
        })
        .unwrap_or_else(|| panic!("no {id} at {file}:{line} in {entries:#}"))
}

fn defect_kinds(item: &serde_json::Value) -> Vec<&str> {
    item["defects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|defect| defect["kind"].as_str().unwrap())
        .collect()
}

#[test]
fn json_drops_an_invalid_reference_together_with_its_filtered_out_item() {
    // given
    let project = with_project(
        "json-tags-invalid-reference",
        &[(
            "spec.md",
            &[
                "# A",
                "`req:a#1`",
                "",
                "Tags: Skip",
                "Needs: not/valid",
                "",
                "# B",
                "`req:b#1`",
                "",
                "Tags: Keep",
            ],
        )],
    );

    // when
    let unfiltered = run(&project, &["--json"]);
    let filtered = run(&project, &["--json", "--tags", "Keep"]);

    // then
    assert_eq!(unfiltered.status.code(), Some(1), "{}", stderr(&unfiltered));
    let unfiltered_report = json_report(&unfiltered);

    let invalid = item_at(&unfiltered_report, "req:a#1", "spec.md", 2);
    assert_eq!(defect_kinds(invalid), ["invalid-reference"]);
    let defect = &invalid["defects"][0];
    assert_eq!(defect["ref"], "not/valid");
    assert_eq!(
        defect["location"],
        serde_json::json!({ "file": "spec.md", "line": 5, "character": 8 })
    );

    let valid = item_at(&unfiltered_report, "req:b#1", "spec.md", 8);
    assert!(defect_kinds(valid).is_empty(), "{valid:#}");

    assert_eq!(filtered.status.code(), Some(0), "{}", stderr(&filtered));
    let filtered_report = json_report(&filtered);
    assert_eq!(filtered_report["problems"], serde_json::json!([]));

    assert_eq!(filtered_report["items"].as_array().unwrap().len(), 1);
    let kept = item_at(&filtered_report, "req:b#1", "spec.md", 8);
    assert!(defect_kinds(kept).is_empty(), "{kept:#}");
}

#[test]
fn json_keeps_problems_when_filtering() {
    // given
    let project = with_project(
        "json-tags-problems",
        &[
            ("spec.md", &["# B", "`req:b#1`", "", "Tags: Keep"]),
            ("orphan.ts", &["// [>>utest:a#1]"]),
        ],
    );

    // when
    let result = run(&project, &["--json", "--tags", "Keep"]);

    // then
    assert_eq!(result.status.code(), Some(1), "{}", stderr(&result));
    let report = json_report(&result);

    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{report:#}");
    assert_eq!(
        problems[0]["location"],
        serde_json::json!({ "file": "orphan.ts", "line": 1, "character": 4 })
    );
    let message = problems[0]["message"].as_str().unwrap();
    assert!(message.contains("[>>utest:a#1]"), "{message}");

    // the problem belongs to no item, so the kept one is not blamed for it
    assert_eq!(report["items"].as_array().unwrap().len(), 1);
    let kept = item_at(&report, "req:b#1", "spec.md", 2);
    assert!(defect_kinds(kept).is_empty(), "{kept:#}");
}

#[test]
fn json_does_not_blame_a_surviving_duplicate_for_a_filtered_out_invalid_reference() {
    // given
    // both items share one ID; only the filtered-out one has an invalid need
    let project = with_project(
        "json-tags-surviving-duplicate",
        &[(
            "spec.md",
            &[
                "# Skipped",
                "`req:b#1`",
                "",
                "Tags: Skip",
                "Needs: not/valid",
                "",
                "# Kept",
                "`req:b#1`",
                "",
                "Tags: Keep",
            ],
        )],
    );

    // when
    let result = run(&project, &["--json", "--tags", "Keep"]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stdout(&result));
    let report = json_report(&result);
    assert_eq!(report["problems"], serde_json::json!([]));

    assert_eq!(report["items"].as_array().unwrap().len(), 1);
    let kept = item_at(&report, "req:b#1", "spec.md", 8);
    assert!(defect_kinds(kept).is_empty(), "{kept:#}");
}

#[test]
fn the_first_forwarding_by_file_path_wins_whatever_the_argument_order() {
    // given
    let project = with_project(
        "forwarding-first-wins",
        &[
            ("b.md", &["[req:a#1.0 --> dsn:missing#1]"]),
            (
                "a.md",
                &["`req:a#1`", "", "`dsn:z#1`", "", "[req:a#1 --> dsn:z#1]"],
            ),
        ],
    );

    // when
    let result = run(&project, &["--json", "b.md", "a.md"]);

    // then
    assert_eq!(result.status.code(), Some(1), "{}", stderr(&result));
    let report = json_report(&result);

    let winner = forward_at(&report, "req:a#1", "a.md", 5);
    assert_eq!(winner["to"], "dsn:z#1");
    assert_eq!(winner["effective"], true);

    let loser = forward_at(&report, "req:a#1.0", "b.md", 1);
    assert_eq!(loser["to"], "dsn:missing#1");
    assert_eq!(loser["effective"], false);
    assert_eq!(loser["voidedBy"], "duplicate");

    // no uncovered-forward, although the loser's target does not exist
    let source = item_at(&report, "req:a#1", "a.md", 1);
    assert_eq!(source["forwardsTo"], "dsn:z#1");
    assert_eq!(defect_kinds(source), ["duplicate-forwarding"]);
}

#[test]
fn format_json_produces_the_same_document_as_the_shorthand() {
    // given
    let project = with_project(
        "format-json",
        &[("spec.md", JSON_SPEC), ("login.ts", &["// [impl:login#1]"])],
    );
    let shorthand = run(&project, &["--json"]);
    let spellings = [
        vec!["-f", "json"],
        vec!["--format", "json"],
        vec!["--format=json"],
    ];

    for args in spellings {
        // when
        let result = run(&project, &args);

        // then
        assert_eq!(result.status.code(), Some(0), "{args:?}");
        assert_eq!(stdout(&result), stdout(&shorthand), "{args:?}");
    }
}

#[test]
fn format_text_produces_the_same_report_as_the_default() {
    // given
    let project = with_project(
        "format-text",
        &[("spec.md", JSON_SPEC), ("login.ts", &["// [impl:login#1]"])],
    );
    let default_run = run(&project, &[]);

    // when
    let explicit = run(&project, &["-f", "text"]);

    // then
    assert_eq!(stdout(&explicit), stdout(&default_run));
}

#[test]
fn usage_errors_reach_stderr_with_empty_stdout() {
    // given
    let project = with_project("usage", &[]);
    let cases = [
        (vec!["--json=pretty"], "option --json does not take a value"),
        (
            vec!["-f", "yaml"],
            "invalid value for -f: \"yaml\" (expected \"text\" or \"json\")",
        ),
        (vec!["--format"], "missing value for --format"),
        (
            vec!["--tags", ","],
            "invalid value for --tags: \",\" (expected at least one tag)",
        ),
        (
            vec!["--json", "-v"],
            "-v/--verbose applies to the text format only",
        ),
        (
            vec!["--json", "--format", "text"],
            "the report format is already selected by --json",
        ),
        (
            vec!["--json", "--format", "json"],
            "the report format is already selected by --json",
        ),
        (
            vec!["--json", "--json"],
            "the report format is already selected by --json",
        ),
    ];

    for (args, expected) in cases {
        // when
        let result = run(&project, &args);

        // then
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert_eq!(stdout(&result), "", "{args:?}");
        assert!(
            stderr(&result).contains(expected),
            "{args:?}: {}",
            stderr(&result)
        );
    }
}

// the CLI writes synchronously and lets the process end on its own, so a
// document far beyond any pipe buffer arrives whole
#[test]
fn a_report_larger_than_the_pipe_buffer_is_written_whole() {
    // given
    const BIG_ITEM_COUNT: usize = 400;
    let mut spec: Vec<String> = Vec::new();
    let mut impl_lines: Vec<String> = Vec::new();
    for i in 0..BIG_ITEM_COUNT {
        spec.push(format!("# Requirement number {i} of an oversized report"));
        spec.push(format!("`req:item-{i}#1`"));
        spec.push(String::new());
        spec.push(format!("Needs: impl:item-{i}#1"));
        spec.push(String::new());
        impl_lines.push(format!("// [impl:item-{i}#1]"));
    }
    let spec_refs: Vec<&str> = spec.iter().map(String::as_str).collect();
    let impl_refs: Vec<&str> = impl_lines.iter().map(String::as_str).collect();
    let project = with_project(
        "big",
        &[
            ("spec.md", spec_refs.as_slice()),
            ("impl.ts", impl_refs.as_slice()),
        ],
    );

    // when
    let result = run(&project, &["--json"]);

    // then
    assert_eq!(result.status.code(), Some(0));
    assert!(
        result.stdout.len() > 65536,
        "too small to exercise the pipe: {}",
        result.stdout.len()
    );
    let document: serde_json::Value = serde_json::from_str(&stdout(&result)).unwrap();
    assert_eq!(
        document["items"].as_array().unwrap().len(),
        BIG_ITEM_COUNT * 2
    );
}

#[test]
fn a_leading_byte_order_mark_is_ignored() {
    // given
    let project = with_project("bom", &[("login.ts", &["// [impl:login#1]"])]);
    std::fs::write(
        project.path().join("spec.md"),
        b"\xEF\xBB\xBF`req:login#1`\n\nNeeds: impl:login#1\n",
    )
    .unwrap();

    // when
    let result = run(&project, &["--json"]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stderr(&result));
    let document: serde_json::Value = serde_json::from_str(&stdout(&result)).unwrap();
    let item = document["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "req:login#1")
        .expect("the item on the first line is defined");
    // the mark is no character of line 1: the ID's backtick is column 1
    assert_eq!(item["location"]["line"], 1);
    assert_eq!(item["location"]["character"], 1);
}

#[test]
fn undecodable_bytes_are_replaced_rather_than_failing_the_run() {
    // given
    let project = with_project(
        "invalid-utf8",
        &[("spec.md", &["`req:login#1`", "", "Needs: impl:login#1"])],
    );
    std::fs::write(
        project.path().join("login.ts"),
        b"// caf\xE9 [impl:login#1]\n",
    )
    .unwrap();

    // when
    let result = run(&project, &[]);

    // then
    assert_eq!(result.status.code(), Some(0), "{}", stdout(&result));
    assert!(stdout(&result).ends_with("ok\n"));
}

fn write_project_file(project: &TempDirectory, path: &str, content: &str) {
    let path = project.path().join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

// Isolate ambient Git configuration in the child,
// without changing the test process's environment or requiring Git.
fn isolated_scan(project: &TempDirectory, args: &[&str]) -> Output {
    let configuration = project.path().join("configuration");
    std::fs::create_dir_all(&configuration).unwrap();
    Command::new(env!("CARGO_BIN_EXE_flashtrace"))
        .args(args)
        .current_dir(project.path().join("repository"))
        .env("HOME", &configuration)
        .env("USERPROFILE", &configuration)
        .env("XDG_CONFIG_HOME", &configuration)
        .env("PATH", "")
        .output()
        .unwrap()
}

fn scanned_items(output: &Output) -> Vec<String> {
    assert_eq!(output.status.code(), Some(0), "{}", stderr(output));
    assert_eq!(stderr(output), "");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut identifiers: Vec<String> = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_string())
        .collect();
    identifiers.sort();
    identifiers
}

fn with_nested_ignore_rules(name: &str) -> TempDirectory {
    let project = with_project(name, &[]);
    write_project_file(&project, ".gitignore", "parent.ts\n");
    write_project_file(
        &project,
        "repository/.gitignore",
        "*.md\n!keep.md\n!child/\n",
    );
    write_project_file(&project, "repository/.ignore", "!override.md\n");
    write_project_file(
        &project,
        "repository/child/.gitignore",
        "!nested.md\nparent.md\n",
    );
    for (path, identifier) in [
        ("keep.md", "keep"),
        ("drop.md", "drop"),
        ("override.md", "override"),
        ("child/nested.md", "nested"),
        ("child/parent.md", "parent"),
    ] {
        write_project_file(
            &project,
            &format!("repository/{path}"),
            &format!("`req:{identifier}#1`"),
        );
    }
    write_project_file(
        &project,
        "repository/child/parent.ts",
        "// [req:excluded#1]",
    );
    project
}

#[test]
fn nested_parent_and_ignore_rules_apply_without_git() {
    // given
    let project = with_nested_ignore_rules("nested-ignore");

    // when
    let result = isolated_scan(&project, &["--json"]);

    // then
    assert_eq!(
        scanned_items(&result),
        ["req:keep#1", "req:nested#1", "req:override#1"]
    );
}

#[test]
fn a_scanned_subdirectory_inherits_the_ignore_rules_of_its_parents() {
    // given
    let project = with_nested_ignore_rules("nested-ignore-subdirectory");

    // when
    let result = isolated_scan(&project, &["--json", "child"]);

    // then
    assert_eq!(scanned_items(&result), ["req:nested#1"]);
}

fn with_metadata_dependencies_and_hidden_content(name: &str) -> TempDirectory {
    let project = with_project(name, &[]);
    for (path, identifier) in [
        (".git/internal.md", "metadata"),
        ("nested/.git/internal.md", "nestedmetadata"),
        ("node_modules/package/spec.md", "dependency"),
        ("nested/node_modules/package/spec.md", "nesteddependency"),
        (".github/workflows/spec.md", "workflow"),
        (".hidden.md", "hidden"),
        ("visible.md", "visible"),
    ] {
        write_project_file(
            &project,
            &format!("repository/{path}"),
            &format!("`req:{identifier}#1`"),
        );
    }
    project
}

#[test]
fn metadata_and_dependencies_are_excluded_but_hidden_content_is_scanned_and_inputs_are_deduplicated()
 {
    // given
    let project = with_metadata_dependencies_and_hidden_content("hidden-ignore");

    // when
    let result = isolated_scan(&project, &["--json", ".", ".github", "visible.md"]);

    // then
    assert_eq!(
        scanned_items(&result),
        ["req:hidden#1", "req:visible#1", "req:workflow#1"]
    );
}

#[test]
fn metadata_and_dependency_directories_stay_excluded_when_given_explicitly() {
    // given
    let project = with_metadata_dependencies_and_hidden_content("hidden-ignore-directories");

    // when
    let results: Vec<Output> = [".git", "node_modules", "nested/node_modules"]
        .iter()
        .map(|directory| isolated_scan(&project, &["--json", directory]))
        .collect();

    // then
    for result in &results {
        assert!(scanned_items(result).is_empty());
    }
}

#[test]
fn an_explicit_file_inside_a_dependency_directory_is_scanned() {
    // given
    let project = with_metadata_dependencies_and_hidden_content("hidden-ignore-explicit-file");

    // when
    let result = isolated_scan(&project, &["--json", "node_modules/package/spec.md"]);

    // then
    assert_eq!(scanned_items(&result), ["req:dependency#1"]);
}

fn with_local_and_global_excludes(name: &str) -> TempDirectory {
    let project = with_project(name, &[]);
    write_project_file(&project, "repository/.git/info/exclude", "local.md\n");
    write_project_file(&project, "configuration/git/ignore", "global.md\n");
    for name in ["local", "global", "keep"] {
        write_project_file(
            &project,
            &format!("repository/{name}.md"),
            &format!("`req:{name}#1`"),
        );
    }
    project
}

#[test]
fn local_and_global_git_excludes_apply_without_a_git_executable() {
    // given
    let project = with_local_and_global_excludes("global-ignore");

    // when
    let result = isolated_scan(&project, &["--json"]);

    // then
    assert_eq!(scanned_items(&result), ["req:keep#1"]);
}

#[test]
fn a_configured_excludes_file_replaces_the_default_global_excludes() {
    // given
    let project = with_local_and_global_excludes("configured-ignore");
    write_project_file(&project, "configuration/custom-ignore", "keep.md\n");
    let ignore_path = project
        .path()
        .join("configuration/custom-ignore")
        .to_string_lossy()
        .replace('\\', "/");
    write_project_file(
        &project,
        "configuration/.gitconfig",
        &format!("[core]\nexcludesFile = \"{ignore_path}\"\n"),
    );

    // when
    let result = isolated_scan(&project, &["--json"]);

    // then
    assert_eq!(scanned_items(&result), ["req:global#1"]);
}

fn with_ignored_spec_and_code_files(name: &str) -> TempDirectory {
    let project = with_project(name, &[]);
    write_project_file(&project, "repository/.gitignore", "*.md\n");
    write_project_file(&project, "repository/.ignore", "*.ts\n");
    write_project_file(
        &project,
        "repository/ignored.md",
        "`req:explicit#1`\n\nNeeds: req:code#1",
    );
    write_project_file(&project, "repository/ignored.ts", "// [req:code#1]");
    project
}

#[test]
fn gitignore_and_ignore_rules_exclude_files_from_a_directory_scan() {
    // given
    let project = with_ignored_spec_and_code_files("explicit-ignore-directory");

    // when
    let result = isolated_scan(&project, &["--json"]);

    // then
    assert!(scanned_items(&result).is_empty());
}

#[test]
fn explicit_files_bypass_ignore_rules_but_still_require_supported_extensions() {
    // given
    let project = with_ignored_spec_and_code_files("explicit-ignore");
    write_project_file(
        &project,
        "repository/unsupported.unknown",
        "`req:unsupported#1`",
    );

    // when
    let result = isolated_scan(
        &project,
        &["--json", "ignored.md", "ignored.ts", "unsupported.unknown"],
    );

    // then
    assert_eq!(scanned_items(&result), ["req:code#1", "req:explicit#1"]);
}
