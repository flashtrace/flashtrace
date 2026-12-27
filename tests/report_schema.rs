/*
 * The JSON report against its published contract.
 *
 * Three layers. Formal JSON Schema validation through the jsonschema crate.
 * A producer-side strictness walk the schema deliberately does not
 * express: everything emitted must be documented, or the schema has fallen
 * behind. And the invariants the schema cannot express - the inverse edges,
 * the summary counts, the orderings - checked on every document the suite
 * can lay hands on, including the committed e2e snapshots.
 */

use std::collections::HashSet;
use std::fmt::{Debug, Display};
use std::path::{Path, PathBuf};

use serde_json::Value;

use flashtrace::analyze::analyze;
use flashtrace::parse_code::parse_code;
use flashtrace::parse_markdown::parse_markdown;
use flashtrace::report_json::{build_report_document, serialize_report_document};

fn repo_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn schema() -> Value {
    serde_json::from_str(&std::fs::read_to_string(repo_path("schemas/report/v0.json")).unwrap())
        .unwrap()
}

// the document's departures from the schema: formal validation, then the
// producer-side walk for undocumented fields
fn schema_errors(document: &Value) -> Vec<String> {
    let schema = schema();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let mut errors: Vec<String> = validator
        .iter_errors(document)
        .map(|error| {
            let pointer = error.instance_path().to_string();
            let path = location(&pointer);
            format!("{path}: {error}")
        })
        .collect();
    collect_undocumented_fields(document, &schema, &schema, "", &mut errors);
    errors
}

// a JSON Pointer as the failure reports show it: the root, the empty
// pointer, gets a name
fn location(pointer: &str) -> &str {
    if pointer.is_empty() {
        "(root)"
    } else {
        pointer
    }
}

// one JSON Pointer reference token, escaped per RFC 6901
fn pointer_token(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

// every failed check on one document. The invariants read the shape the
// schema guarantees, so they run only once the document matches it.
fn document_errors(document: &Value) -> Vec<String> {
    let errors = schema_errors(document);
    if !errors.is_empty() {
        return errors;
    }
    invariant_errors(document)
}

// The schema leaves unknown fields unconstrained so a consumer can read a
// newer document. As the producer we hold ourselves to the stricter rule:
// everything we emit must be described, or the schema has fallen behind.
fn collect_undocumented_fields(
    value: &Value,
    node: &Value,
    schema: &Value,
    pointer: &str,
    errors: &mut Vec<String>,
) {
    if let Some(reference) = node.get("$ref").and_then(Value::as_str) {
        let target = reference
            .trim_start_matches("#/")
            .split('/')
            .fold(schema, |step, key| &step[key]);
        collect_undocumented_fields(value, target, schema, pointer, errors);
        return;
    }
    if let Some(branches) = node.get("oneOf").and_then(Value::as_array) {
        // only the branch the value matches documents it: another branch's
        // properties would call the matched branch's fields undocumented. The
        // schema leaves unknown fields open, so an undocumented field never
        // stops a branch from matching and is still caught inside it.
        for branch in branches
            .iter()
            .filter(|branch| matches(value, branch, schema))
        {
            collect_undocumented_fields(value, branch, schema, pointer, errors);
        }
        return;
    }
    if let (Some(object), Some(properties)) = (
        value.as_object(),
        node.get("properties").and_then(Value::as_object),
    ) {
        for (key, child) in object {
            match properties.get(key) {
                None => errors.push(format!(
                    "{}: undocumented field \"{key}\"",
                    location(pointer)
                )),
                Some(child_node) => collect_undocumented_fields(
                    child,
                    child_node,
                    schema,
                    &format!("{pointer}/{}", pointer_token(key)),
                    errors,
                ),
            }
        }
    }
    if let (Some(entries), Some(items_node)) = (value.as_array(), node.get("items")) {
        for (index, entry) in entries.iter().enumerate() {
            collect_undocumented_fields(
                entry,
                items_node,
                schema,
                &format!("{pointer}/{index}"),
                errors,
            );
        }
    }
}

// whether the value satisfies one subschema; the subschema is validated with
// the root's dialect and $defs, so its local $refs resolve as in the schema
fn matches(value: &Value, subschema: &Value, schema: &Value) -> bool {
    let mut standalone = subschema.clone();
    standalone["$schema"] = schema["$schema"].clone();
    standalone["$defs"] = schema["$defs"].clone();
    jsonschema::is_valid(&standalone, value)
}

// the keywords collect_undocumented_fields descends through to reach a field
const FOLLOWED_KEYWORDS: [&str; 4] = ["$ref", "oneOf", "properties", "items"];
// keywords that describe or constrain a value without naming its fields
const NEUTRAL_KEYWORDS: [&str; 10] = [
    "$schema",
    "$id",
    "$defs",
    "title",
    "description",
    "type",
    "enum",
    "const",
    "minimum",
    "required",
];
// the walk follows a $ref and nothing beside it, so only annotations may sit
// next to one
const REFERENCE_COMPANIONS: [&str; 2] = ["title", "description"];

// the places in a schema the walk would pass over without looking
fn unknown_keywords(node: &Value, path: &str, found: &mut Vec<String>) {
    let Some(object) = node.as_object() else {
        return;
    };
    let beside_reference = object.contains_key("$ref");
    for (keyword, child) in object {
        let keyword = keyword.as_str();
        let at = format!("{path}/{keyword}");
        if beside_reference && keyword != "$ref" && !REFERENCE_COMPANIONS.contains(&keyword) {
            found.push(format!("{at} (beside $ref)"));
            continue;
        }
        if !FOLLOWED_KEYWORDS.contains(&keyword) && !NEUTRAL_KEYWORDS.contains(&keyword) {
            found.push(at);
            continue;
        }
        match keyword {
            "properties" | "$defs" => {
                for (name, subschema) in child.as_object().unwrap() {
                    unknown_keywords(subschema, &format!("{at}/{}", pointer_token(name)), found);
                }
            }
            "oneOf" => {
                for (index, branch) in child.as_array().unwrap().iter().enumerate() {
                    unknown_keywords(branch, &format!("{at}/{index}"), found);
                }
            }
            "items" => unknown_keywords(child, &at, found),
            _ => {}
        }
    }
}

fn pairs(list: &[(String, String)]) -> HashSet<String> {
    list.iter()
        .map(|(from, to)| format!("{from} -> {to}"))
        .collect()
}

fn string_of(value: &Value) -> String {
    value.as_str().unwrap().to_string()
}

// The checks record a failure instead of panicking, so one run reports every
// broken invariant; expect_eq carries both values along as assert_eq! prints
// them.
fn expect(errors: &mut Vec<String>, condition: bool, message: impl Display) {
    if !condition {
        errors.push(message.to_string());
    }
}

fn expect_eq<Left, Right>(errors: &mut Vec<String>, left: Left, right: Right, message: impl Display)
where
    Left: PartialEq<Right> + Debug,
    Right: Debug,
{
    if left != right {
        errors.push(format!(
            "{message}\n    left: {left:?}\n   right: {right:?}"
        ));
    }
}

fn invariant_errors(document: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    check_item_statuses(&mut errors, document);
    check_item_defects(&mut errors, document);
    check_need_edges(&mut errors, document);
    check_forwarding(&mut errors, document);
    check_summary(&mut errors, document);
    check_locations(&mut errors, document);
    errors
}

fn items_of(document: &Value) -> &Vec<Value> {
    document["items"].as_array().unwrap()
}

fn defined_ids(items: &[Value]) -> HashSet<String> {
    items.iter().map(|item| string_of(&item["id"])).collect()
}

// status is the label; defective and deepCovered are the two axes behind it
fn check_item_statuses(errors: &mut Vec<String>, document: &Value) {
    for item in items_of(document) {
        let expected = if item["defective"].as_bool().unwrap() {
            "defective"
        } else if item["deepCovered"].as_bool().unwrap() {
            "deep-covered"
        } else {
            "shallow-covered"
        };
        expect_eq(
            errors,
            item["status"].as_str(),
            Some(expected),
            format!("{} status disagrees", item["id"]),
        );
        expect_eq(
            errors,
            item["defective"].as_bool().unwrap(),
            !item["defects"].as_array().unwrap().is_empty(),
            format!("{} defective disagrees", item["id"]),
        );
    }
}

fn check_item_defects(errors: &mut Vec<String>, document: &Value) {
    let items = items_of(document);

    // covers[].status is the classification behind the cover defects
    for item in items {
        let refs_with = |kind: &str| -> HashSet<String> {
            item["defects"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|defect| defect["kind"] == kind)
                .map(|defect| string_of(&defect["ref"]))
                .collect()
        };
        let covers_with = |status: &str| -> HashSet<String> {
            item["covers"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|cover| cover["status"] == status)
                .map(|cover| string_of(&cover["ref"]))
                .collect()
        };
        expect_eq(
            errors,
            covers_with("orphaned"),
            refs_with("orphaned-cover"),
            format!("{} orphaned", item["id"]),
        );
        expect_eq(
            errors,
            covers_with("unwanted"),
            refs_with("unwanted-cover"),
            format!("{} unwanted", item["id"]),
        );
    }

    // existingRevisions accompanies the hint in the message, and only then
    for item in items {
        for defect in item["defects"].as_array().unwrap() {
            expect_eq(
                errors,
                defect.get("existingRevisions").is_some(),
                defect["message"]
                    .as_str()
                    .unwrap()
                    .contains("(revision mismatch:"),
                format!(
                    "{} defect {} existingRevisions presence",
                    item["id"], defect["kind"]
                ),
            );
        }
    }
}

fn check_need_edges(errors: &mut Vec<String>, document: &Value) {
    let items = items_of(document);
    let defined_ids = defined_ids(items);

    // every resolvedTo entry names an item that exists
    for item in items {
        for need in item["needs"].as_array().unwrap() {
            for id in need["resolvedTo"].as_array().unwrap() {
                expect(
                    errors,
                    defined_ids.contains(id.as_str().unwrap()),
                    format!(
                        "{} needs {} resolving to unknown {id}",
                        item["id"], need["ref"]
                    ),
                );
            }
        }
    }

    // wantedBy is exactly the inverse of needs[].resolvedTo
    let wants_forward: Vec<(String, String)> = items
        .iter()
        .flat_map(|item| {
            item["needs"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(move |need| {
                    need["resolvedTo"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(move |id| (string_of(&item["id"]), string_of(id)))
                })
        })
        .collect();
    let wants_inverse: Vec<(String, String)> = items
        .iter()
        .flat_map(|item| {
            item["wantedBy"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |wanter| (string_of(&wanter["id"]), string_of(&item["id"])))
        })
        .collect();
    expect_eq(
        errors,
        pairs(&wants_inverse),
        pairs(&wants_forward),
        "wantedBy inverse",
    );
}

fn check_forwarding(errors: &mut Vec<String>, document: &Value) {
    let items = items_of(document);
    let defined_ids = defined_ids(items);

    // forwardedFrom is exactly the inverse of forwardsTo, over existing targets
    let forwards_forward: Vec<(String, String)> = items
        .iter()
        .filter(|item| {
            !item["forwardsTo"].is_null()
                && defined_ids.contains(item["forwardsTo"].as_str().unwrap())
        })
        .map(|item| (string_of(&item["id"]), string_of(&item["forwardsTo"])))
        .collect();
    let forwards_inverse: Vec<(String, String)> = items
        .iter()
        .flat_map(|item| {
            item["forwardedFrom"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |source| (string_of(&source["id"]), string_of(&item["id"])))
        })
        .collect();
    expect_eq(
        errors,
        pairs(&forwards_inverse),
        pairs(&forwards_forward),
        "forwardedFrom inverse",
    );

    // forwardsTo mirrors exactly the effective declarations
    let mirrored: Vec<(String, String)> = items
        .iter()
        .filter(|item| !item["forwardsTo"].is_null())
        .map(|item| (string_of(&item["id"]), string_of(&item["forwardsTo"])))
        .collect();
    let effective: Vec<(String, String)> = document["forwards"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|forward| forward["effective"].as_bool().unwrap())
        .map(|forward| (string_of(&forward["from"]), string_of(&forward["to"])))
        .collect();
    expect_eq(
        errors,
        pairs(&mirrored),
        pairs(&effective),
        "forwardsTo mirror",
    );

    // voidedBy is present exactly when the declaration is not effective
    for forward in document["forwards"].as_array().unwrap() {
        expect_eq(
            errors,
            forward.get("voidedBy").is_some(),
            !forward["effective"].as_bool().unwrap(),
            format!(
                "voidedBy presence on {} --> {}",
                forward["from"], forward["to"]
            ),
        );
    }
}

// the summary counts what the arrays hold
fn check_summary(errors: &mut Vec<String>, document: &Value) {
    let items = items_of(document);
    let defective_items = items
        .iter()
        .filter(|item| item["defective"].as_bool().unwrap())
        .count();
    let spec_items = items.iter().filter(|item| item["origin"] == "spec").count();
    let shallow_covered_items = items
        .iter()
        .filter(|item| {
            !item["defective"].as_bool().unwrap() && !item["deepCovered"].as_bool().unwrap()
        })
        .count();
    let problems = document["problems"].as_array().unwrap().len();
    let summary = &document["summary"];
    for (field, count) in [
        ("items", items.len()),
        ("specItems", spec_items),
        ("codeItems", items.len() - spec_items),
        ("okItems", items.len() - defective_items),
        ("defectiveItems", defective_items),
        ("shallowCoveredItems", shallow_covered_items),
        ("problems", problems),
    ] {
        expect_eq(
            errors,
            &summary[field],
            count,
            format!("summary.{field} disagrees with the arrays"),
        );
    }
    expect_eq(
        errors,
        document["ok"].as_bool().unwrap(),
        defective_items == 0 && problems == 0,
        "ok disagrees",
    );
}

fn check_locations(errors: &mut Vec<String>, document: &Value) {
    let items = items_of(document);

    // located arrays are sorted by location: file, then line, then character
    let sort_key = |entry: &Value| -> (String, u64, u64) {
        let location = &entry["location"];
        (
            string_of(&location["file"]),
            location["line"].as_u64().unwrap(),
            location["character"].as_u64().unwrap(),
        )
    };
    let mut located: Vec<(String, Vec<Value>)> = vec![
        ("items".to_string(), items.clone()),
        (
            "forwards".to_string(),
            document["forwards"].as_array().unwrap().clone(),
        ),
        (
            "problems".to_string(),
            document["problems"].as_array().unwrap().clone(),
        ),
    ];
    for item in items {
        located.push((
            format!("{}.wantedBy", item["id"]),
            item["wantedBy"].as_array().unwrap().clone(),
        ));
        located.push((
            format!("{}.forwardedFrom", item["id"]),
            item["forwardedFrom"].as_array().unwrap().clone(),
        ));
    }
    for (name, list) in located {
        let keys: Vec<_> = list.iter().map(&sort_key).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        expect_eq(
            errors,
            keys,
            sorted,
            format!("{name} is not sorted by location"),
        );
    }

    // `/` separates paths on every platform; no file name used here holds a
    // backslash of its own, so any backslash is a leaked Windows separator
    for entry in items
        .iter()
        .chain(document["forwards"].as_array().unwrap())
        .chain(document["problems"].as_array().unwrap())
    {
        let file = &entry["location"]["file"];
        expect(
            errors,
            !file.as_str().unwrap().contains('\\'),
            format!("{file} carries a backslash"),
        );
    }
}

// every kind of item, edge, defect, void reason and problem in one run
fn build_everything() -> Value {
    let md = [
        "# Titled",
        "`req:a#1`",
        "",
        "Tags: web",
        "",
        "Needs: impl:a#1, dsn:missing#2, impl:wild#3.x, not/valid",
        "",
        "Covers: req:wants#1, req:nowant#1, req:gone#1",
        "",
        "`req:wants#1`",
        "",
        "Needs: req:a#1",
        "",
        "`req:nowant#1`",
        "",
        "`req:legacy#1`",
        "",
        "`req:dup#1`",
        "",
        "`dsn:b#1`",
        "",
        "`dsn:c#1`",
        "",
        "`req:eta#1`",
        "",
        "`req:twice#1`",
        "",
        "`req:twice#1`",
        "",
        "`req:fwdgone#1`",
        "",
        "`[req:legacy#1 --> req:a#1]`",
        "`[req:dup#1 --> dsn:b#1]`",
        "`[req:dup#1 --> dsn:c#1]`",
        "`[req:eta#1 --> req:eta#1]`",
        "`[req:ghost#1 --> dsn:b#1]`",
        "`[req:fwdgone#1 --> dsn:b#9]`",
    ];
    let code = [
        "// [impl:a#1]",
        "// [impl:wild#3.2]",
        "// [impl:stray#1]",
        "// [>>utest:orphan#1]",
    ];

    let mut problems = Vec::new();
    let mut forwards = Vec::new();
    let mut items = parse_markdown("docs/spec.md", &md.join("\n"), &mut problems, &mut forwards);
    items.extend(parse_code(
        "src/impl.js",
        &code.join("\n"),
        &mut problems,
        &mut forwards,
    ));
    analyze(&mut items, &mut forwards, &mut problems);
    let document = build_report_document(&items, &forwards, &problems, Path::new(""), "9.9.9");
    serde_json::from_str(&serialize_report_document(&document)).unwrap()
}

#[test]
fn the_reference_document_matches_the_schema_and_its_invariants() {
    // given
    let document = build_everything();

    // when
    let errors = document_errors(&document);

    // then
    assert!(
        errors.is_empty(),
        "reference document:\n  {}",
        errors.join("\n  ")
    );
}

// the values the reference document reaches equal those the schema lists at
// `schema_path`, so a value the document never produces fails here
fn assert_reaches_every_listed(reached: HashSet<String>, schema_path: &[&str]) {
    let mut node = &schema();
    for key in schema_path {
        node = &node[key];
    }
    let mut listed: Vec<String> = node.as_array().unwrap().iter().map(string_of).collect();
    listed.sort();
    let mut reached: Vec<String> = reached.into_iter().collect();
    reached.sort();
    assert_eq!(
        reached,
        listed,
        "values listed at {}",
        schema_path.join("/")
    );
}

#[test]
fn the_reference_document_reaches_every_defect_kind() {
    // given
    let document = build_everything();

    // when
    let kinds = items_of(&document)
        .iter()
        .flat_map(|item| {
            item["defects"]
                .as_array()
                .unwrap()
                .iter()
                .map(|defect| string_of(&defect["kind"]))
        })
        .collect();

    // then
    assert_reaches_every_listed(kinds, &["$defs", "defect", "properties", "kind", "enum"]);
}

#[test]
fn the_reference_document_reaches_every_void_reason() {
    // given
    let document = build_everything();

    // when
    let reasons = document["forwards"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|forward| !forward["effective"].as_bool().unwrap())
        .map(|forward| string_of(&forward["voidedBy"]))
        .collect();

    // then
    assert_reaches_every_listed(
        reasons,
        &["$defs", "forward", "properties", "voidedBy", "enum"],
    );
}

#[test]
fn the_reference_document_reaches_every_item_status() {
    // given
    let document = build_everything();

    // when
    let statuses = items_of(&document)
        .iter()
        .map(|item| string_of(&item["status"]))
        .collect();

    // then
    assert_reaches_every_listed(statuses, &["$defs", "item", "properties", "status", "enum"]);
}

#[test]
fn the_reference_document_reaches_every_cover_status() {
    // given
    let document = build_everything();

    // when
    let statuses = items_of(&document)
        .iter()
        .flat_map(|item| {
            item["covers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|cover| string_of(&cover["status"]))
        })
        .collect();

    // then
    assert_reaches_every_listed(
        statuses,
        &["$defs", "cover", "properties", "status", "enum"],
    );
}

#[test]
fn the_reference_document_reaches_every_origin() {
    // given
    let document = build_everything();

    // when
    let origins = items_of(&document)
        .iter()
        .map(|item| string_of(&item["origin"]))
        .collect();

    // then
    assert_reaches_every_listed(origins, &["$defs", "item", "properties", "origin", "enum"]);
}

#[test]
fn the_reference_document_reaches_a_problem() {
    // when
    let document = build_everything();

    // then
    assert!(
        !document["problems"].as_array().unwrap().is_empty(),
        "no problem reached"
    );
}

#[test]
fn every_committed_json_snapshot_matches_the_schema_and_its_invariants() {
    // given
    let mut names: Vec<String> = std::fs::read_dir(repo_path("tests/e2e-expect"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".json.txt"))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no JSON snapshots found to check");

    // when
    // every snapshot is checked before the test fails, so one run names all
    // the broken ones
    let mut errors = Vec::new();
    for name in &names {
        let text = std::fs::read_to_string(repo_path("tests/e2e-expect").join(name)).unwrap();
        let found = match serde_json::from_str::<Value>(&text) {
            Ok(document) => document_errors(&document),
            Err(error) => vec![format!("not JSON: {error}")],
        };
        errors.extend(found.into_iter().map(|error| format!("{name}: {error}")));
    }

    // then
    assert!(errors.is_empty(), "snapshots:\n  {}", errors.join("\n  "));
}

#[test]
fn the_documented_fields_walk_follows_only_the_matching_one_of_branch() {
    // given
    // two object shapes: a value of one shape must not be held to the other
    let schema = serde_json::json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$defs": {
            "byName": {
                "type": "object",
                "required": ["name"],
                "properties": { "name": { "type": "string" } }
            },
            "byNumber": {
                "type": "object",
                "required": ["number"],
                "properties": { "number": { "type": "integer" } }
            }
        },
        "oneOf": [{ "$ref": "#/$defs/byName" }, { "$ref": "#/$defs/byNumber" }]
    });
    let cases: [(Value, Vec<&str>); 3] = [
        (serde_json::json!({ "name": "a" }), vec![]),
        (serde_json::json!({ "number": 1 }), vec![]),
        // an undocumented field still fails inside the branch the value matches
        (
            serde_json::json!({ "name": "a", "extra": true }),
            vec!["(root): undocumented field \"extra\""],
        ),
    ];

    for (value, expected) in cases {
        // when
        let mut undocumented = Vec::new();
        collect_undocumented_fields(&value, &schema, &schema, "", &mut undocumented);

        // then
        assert_eq!(undocumented, expected, "{value}");
    }
}

#[test]
fn the_schema_uses_only_keywords_the_undocumented_fields_walk_follows() {
    // given
    let schema = schema();

    // when
    let mut found = Vec::new();
    unknown_keywords(&schema, "", &mut found);

    // then
    assert_eq!(
        found,
        Vec::<String>::new(),
        "the walk passes over these; teach it the keywords before the schema uses them"
    );
}

#[test]
fn the_keyword_check_notices_both_ways_a_schema_can_outgrow_the_walk() {
    // given
    let schema = serde_json::json!({
        "properties": { "a": { "allOf": [] } },
        "items": { "$ref": "#/$defs/b", "properties": {} }
    });

    // when
    let mut found = Vec::new();
    unknown_keywords(&schema, "", &mut found);
    found.sort();

    // then
    assert_eq!(
        found,
        ["/items/properties (beside $ref)", "/properties/a/allOf"]
    );
}
