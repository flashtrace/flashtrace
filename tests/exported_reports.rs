/*
 * The exported report functions over records a caller parsed and analyzed
 * itself. The CLI reports its completed analysis directly, so its own suites
 * do not reach them.
 */

use std::path::Path;

use flashtrace::analyze::analyze;
use flashtrace::parse_markdown::parse_markdown;
use flashtrace::report::report;
use flashtrace::report_json::report_json;

#[test]
fn both_reports_return_the_verdict_of_the_analyzed_records() {
    // given
    // (specification, expected)
    let cases = [("`req:a#1`", true), ("`req:a#1`\n\nNeeds: impl:a#1", false)];

    for (specification, expected) in cases {
        let mut problems = Vec::new();
        let mut forwards = Vec::new();
        let mut items = parse_markdown("spec.md", specification, &mut problems, &mut forwards);
        analyze(&mut items, &mut forwards, &mut problems);

        // when
        let text = report(&items, &problems, Path::new(""), true);
        let json = report_json(&items, &forwards, &problems, Path::new(""), "9.9.9");

        // then
        assert_eq!((text, json), (expected, expected), "{specification}");
    }
}
