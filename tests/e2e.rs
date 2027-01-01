/*
 * End-to-end suite: runs the built CLI over the example projects under
 * examples/ and compares full stdout and stderr byte-for-byte against the
 * snapshot files in tests/e2e-expect/. Each example is copied to a fresh temp directory first,
 * so the run is isolated from this repository's git metadata and file
 * collection uses the deterministic walk + sort path.
 *
 * Snapshots are generated from the actual CLI output, never written by hand:
 *   FLASHTRACE_UPDATE_SNAPSHOTS=1 cargo test --test e2e
 * then review the diff before committing.
 */

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use common::TempDirectory;
use regex::Regex;

fn repo_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

// one CLI run per row: example directory, arguments, expected exit code; stdout
// is snapshotted in <example>.<variant>.txt, and stderr in
// <example>.<variant>.stderr.txt, which exists only when stderr is not empty
const STDOUT_SUFFIX: &str = "txt";
const STDERR_SUFFIX: &str = "stderr.txt";

const CASES: &[(&str, &str, &[&str], i32)] = &[
    ("basic", "default", &[], 0),
    ("basic", "verbose", &["-v"], 0),
    ("basic", "json", &["--json"], 0),
    ("shortforms", "default", &[], 0),
    ("shortforms", "verbose", &["-v"], 0),
    ("shortforms", "json", &["--json"], 0),
    ("revisions-and-forwarding", "default", &[], 0),
    ("revisions-and-forwarding", "verbose", &["-v"], 0),
    ("revisions-and-forwarding", "json", &["--json"], 0),
    ("polyglot-web", "default", &[], 0),
    ("polyglot-web", "verbose", &["-v"], 0),
    ("polyglot-web", "tags", &["--tags", "web,data"], 0),
    (
        "polyglot-web",
        "tags-verbose",
        &["-v", "--tags", "web,data"],
        0,
    ),
    (
        "polyglot-web",
        "tags-json",
        &["--json", "--tags", "web,data"],
        0,
    ),
    ("polyglot-web", "json", &["--json"], 0),
    ("hyperglot", "default", &[], 0),
    ("hyperglot", "verbose", &["-v"], 0),
    ("hyperglot", "json", &["--json"], 0),
    ("multiplicity", "default", &[], 0),
    ("multiplicity", "verbose", &["-v"], 0),
    ("multiplicity", "json", &["--json"], 0),
    ("advanced", "default", &[], 0),
    ("advanced", "verbose", &["-v"], 0),
    ("advanced", "json", &["--json"], 0),
    ("diagnostics", "default", &[], 1),
    ("diagnostics", "verbose", &["-v"], 1),
    ("diagnostics", "json", &["--json"], 1),
    ("command-line", "help", &["--help"], 0),
    ("command-line", "unknown-option", &["--nope"], 2),
    ("command-line", "missing-value", &["--format"], 2),
    ("command-line", "invalid-value", &["--format=bogus"], 2),
    (
        "command-line",
        "missing-input",
        &["does-not-exist-anywhere"],
        2,
    ),
];

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn temp_copy(example: &str) -> TempDirectory {
    let copy = TempDirectory::create(&format!("flashtrace-e2e-{example}"));
    copy_tree(&repo_path("examples").join(example), copy.path());
    copy
}

// Windows runs print backslash paths (e.g. tests\store.test.ts); normalize so
// both platforms assert against the same snapshot files. The JSON report's
// `flashtrace` version is provenance only and bumps every release, so pin it
// to a placeholder rather than re-snapshot on each bump.
static VERSION_FIELD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^( {2}"flashtrace": ")[^"]*""#).unwrap());

fn normalize(output: &str) -> String {
    VERSION_FIELD_RE
        .replace(&output.replace('\\', "/"), "${1}<version>\"")
        .into_owned()
}

fn first_difference(expected: &str, actual: &str) -> String {
    let expected_lines: Vec<&str> = expected.split('\n').collect();
    let actual_lines: Vec<&str> = actual.split('\n').collect();
    for i in 0..expected_lines.len().max(actual_lines.len()) {
        if expected_lines.get(i) != actual_lines.get(i) {
            let line = i + 1;
            let expected_line = expected_lines
                .get(i)
                .copied()
                .unwrap_or("<end of snapshot>");
            let actual_line = actual_lines.get(i).copied().unwrap_or("<end of output>");
            return format!(
                "first difference at line {line}:\n  expected: {expected_line:?}\n  actual:   {actual_line:?}"
            );
        }
    }
    "outputs are equal".to_string()
}

fn snapshot_name(example: &str, variant: &str, suffix: &str) -> String {
    format!("{example}.{variant}.{suffix}")
}

// a missing stderr snapshot stands for empty stderr, so the update mode
// removes the file instead of writing an empty one
fn compare_with_snapshot(name: &str, actual: &str, update: bool, absent_means_empty: bool) {
    let file = repo_path("tests/e2e-expect").join(name);
    if update {
        if absent_means_empty && actual.is_empty() {
            if file.exists() {
                std::fs::remove_file(&file).unwrap();
            }
        } else {
            std::fs::write(&file, actual).unwrap();
        }
    }
    let expected = if absent_means_empty && !file.exists() {
        String::new()
    } else {
        std::fs::read_to_string(&file).unwrap()
    };
    if absent_means_empty && file.exists() {
        assert!(
            !expected.is_empty(),
            "{name}: empty snapshot, delete it instead"
        );
    }
    assert_eq!(
        actual,
        expected,
        "{name}: output does not match snapshot
{}",
        first_difference(&expected, actual)
    );
}

#[test]
fn every_example_output_matches_its_snapshot() {
    // With this env variable set, the run rewrites the snapshots (instead of hand-writing them):
    // they may only ever be regenerated if functionalities change intentionally - then be
    // reviewed carefully
    let update = std::env::var_os("FLASHTRACE_UPDATE_SNAPSHOTS").is_some_and(|value| value == "1");
    for (example, variant, args, status) in CASES {
        // given
        let copy = temp_copy(example);

        // when
        let output = Command::new(env!("CARGO_BIN_EXE_flashtrace"))
            .args(*args)
            .current_dir(copy.path())
            .output()
            .unwrap();

        // then
        let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
        let stderr = normalize(&String::from_utf8_lossy(&output.stderr));
        assert_eq!(
            output.status.code(),
            Some(*status),
            "{example} ({variant}): exit code mismatch, stdout:
{stdout}
stderr:
{stderr}"
        );
        compare_with_snapshot(
            &snapshot_name(example, variant, STDOUT_SUFFIX),
            &stdout,
            update,
            false,
        );
        compare_with_snapshot(
            &snapshot_name(example, variant, STDERR_SUFFIX),
            &stderr,
            update,
            true,
        );
    }
}

#[test]
fn every_snapshot_belongs_to_a_case() {
    let known: Vec<String> = CASES
        .iter()
        .flat_map(|(example, variant, _, _)| {
            [STDOUT_SUFFIX, STDERR_SUFFIX].map(|suffix| snapshot_name(example, variant, suffix))
        })
        .collect();
    let mut stale: Vec<String> = std::fs::read_dir(repo_path("tests/e2e-expect"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !known.contains(name))
        .collect();
    stale.sort();
    assert!(
        stale.is_empty(),
        "snapshots without a case in CASES: {}",
        stale.join(", ")
    );
}
