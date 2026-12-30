/*
 * JSON report (--format json): the run as a single JSON document on stdout,
 * in place of the plain-text report. It carries every item with its declared
 * references, their resolution, its defects and the items that want it, plus
 * every forwarding declaration, all problems and the summary.
 *
 * The document is deterministic: items, forwards and problems are sorted by
 * location - file, then line, then character; object keys serialize in a fixed order;
 * the output is two-space indented and ends with a single newline. See
 * schemas/report/v0.json for the contract and docs/json-report.md for how the
 * format is invoked and what it guarantees beyond the schema.
 *
 * The typed document structs declare their fields in the key order the
 * document guarantees; serde_json's pretty printer produces the two-space
 * indentation and separators the format pins (see the serialization tests).
 */

use std::collections::HashMap;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use serde::Serialize;

use crate::analyze::{AnalysisResult, Resolver, Summary, build_resolver, is_clean, status_of};
use crate::defects::{Defect, Problem};
use crate::ids::{Forward, Item, canonical_id, compare_rev, rev_of};
use crate::location::Location;
use crate::paths::display_relative;

// 0 marks the format unstable; it becomes 1 with flashtrace 1.0.0
const SCHEMA_VERSION: u64 = 0;

// a source location, the nested `location` object of every located record.
// The derived order compares
// the fields in declaration order - file (String's Ord is code-point
// lexicographic, as str::cmp), then line, then character - which is exactly
// the documented location order, so sorting by location is sorting by this.
#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocationDocument {
    pub file: String,
    pub line: usize,
    pub character: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ItemReference {
    pub id: String,
    pub location: LocationDocument,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct NeedDocument {
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(rename = "resolvedTo")]
    pub resolved_to: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CoverDocument {
    #[serde(rename = "ref")]
    pub reference: String,
    pub status: &'static str,
}

// defect record in documented key order: location, present exactly when the
// defect carries a source location of its own, sits after ref;
// existingRevisions, when present, before the message
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct DefectDocument {
    pub kind: &'static str,
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationDocument>,
    #[serde(rename = "existingRevisions", skip_serializing_if = "Option::is_none")]
    pub existing_revisions: Option<Vec<String>>,
    pub message: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ItemDocument {
    pub id: String,
    pub title: Option<String>,
    pub origin: &'static str,
    pub tags: Vec<String>,
    pub location: LocationDocument,
    pub status: &'static str,
    pub defective: bool,
    #[serde(rename = "deepCovered")]
    pub deep_covered: bool,
    pub needs: Vec<NeedDocument>,
    pub covers: Vec<CoverDocument>,
    #[serde(rename = "forwardsTo")]
    pub forwards_to: Option<String>,
    #[serde(rename = "forwardedFrom")]
    pub forwarded_from: Vec<ItemReference>,
    pub defects: Vec<DefectDocument>,
    #[serde(rename = "wantedBy")]
    pub wanted_by: Vec<ItemReference>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ForwardDocument {
    pub from: String,
    pub to: String,
    pub location: LocationDocument,
    pub effective: bool,
    #[serde(rename = "voidedBy", skip_serializing_if = "Option::is_none")]
    pub voided_by: Option<&'static str>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ProblemDocument {
    pub location: LocationDocument,
    pub message: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReportDocument {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u64,
    pub flashtrace: String,
    pub ok: bool,
    pub items: Vec<ItemDocument>,
    pub forwards: Vec<ForwardDocument>,
    pub problems: Vec<ProblemDocument>,
    pub summary: Summary,
}

// covers ref -> its status, read off the defects analyze raised rather than
// re-deciding the coverage rules here: it emits orphaned-cover /
// unwanted-cover for exactly the refs that are not valid, so anything
// unmentioned is valid.
fn cover_status_of(item: &Item) -> HashMap<&str, &'static str> {
    let mut status: HashMap<&str, &'static str> = HashMap::new();
    for defect in &item.defects {
        if defect.kind == "orphaned-cover" {
            status.insert(&defect.reference, "orphaned");
        } else if defect.kind == "unwanted-cover" {
            status.insert(&defect.reference, "unwanted");
        }
    }
    status
}

// item -> the items whose effective forwarding targets it. Built from the
// items' own forwards_to rather than from the forwards array, so it is the
// exact inverse of that field by construction and the two cannot disagree.
// A forwards_to naming an item that does not exist contributes nothing.
fn build_forwarded_from(items: &[Item], resolver: &Resolver) -> HashMap<usize, Vec<usize>> {
    let mut forwarded_from: HashMap<usize, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        let Some(forwards_to) = &item.forwards_to else {
            continue;
        };
        if let Some(targets) = resolver.group(&canonical_id(forwards_to)) {
            for &target in targets {
                forwarded_from.entry(target).or_default().push(index);
            }
        }
    }
    forwarded_from
}

struct Locator {
    cwd: PathBuf,
}

impl Locator {
    // the document's `file`: relative to the working directory, with forward
    // slashes on every platform
    fn relative(&self, file: &str) -> String {
        display_relative(&self.cwd, file).replace(MAIN_SEPARATOR, "/")
    }

    fn locate(&self, location: &Location) -> LocationDocument {
        LocationDocument {
            file: self.relative(&location.file),
            line: location.line,
            character: location.character,
        }
    }
}

/// Build the document over records that are already analyzed.
pub fn build_report_document(
    items: &[Item],
    forwards: &[Forward],
    problems: &[Problem],
    cwd: &Path,
    version: &str,
) -> ReportDocument {
    let analysis = AnalysisResult::new(
        items.to_vec(),
        forwards.to_vec(),
        problems.to_vec(),
        build_resolver(items),
    );
    build_analysis_document(&analysis, cwd, version)
}

/// Build the document of a completed analysis.
fn build_analysis_document(analysis: &AnalysisResult, cwd: &Path, version: &str) -> ReportDocument {
    let AnalysisResult {
        items,
        forwards,
        problems,
        resolver,
        summary,
    } = analysis;
    let locator = Locator {
        cwd: cwd.to_path_buf(),
    };
    let forwarded_from = build_forwarded_from(items, resolver);

    // a need's resolution: the matching items' IDs as written, ascending by
    // revision. matches_of filters, so it already hands back an array of its
    // own to sort; each canonical match maps back to the defined spellings
    // behind it.
    let resolved_to = |reference: &str| -> Vec<String> {
        let mut matches: Vec<&String> = resolver.matches_of(reference);
        matches.sort_by(|a, b| compare_rev(rev_of(a), rev_of(b)));
        let mut resolved: Vec<String> = Vec::new();
        for id in matches {
            for &index in resolver.group(id).unwrap() {
                if !resolved.contains(&items[index].id) {
                    resolved.push(items[index].id.clone());
                }
            }
        }
        resolved
    };

    // both inverse edges serialize as located item references, sorted alike
    let item_references = |related: &[usize]| -> Vec<ItemReference> {
        let mut references: Vec<ItemReference> = related
            .iter()
            .map(|&index| ItemReference {
                id: items[index].id.clone(),
                location: locator.locate(&items[index].location),
            })
            .collect();
        references.sort_by(|a, b| a.location.cmp(&b.location));
        references
    };

    let defect_document = |defect: &Defect| -> DefectDocument {
        DefectDocument {
            kind: defect.kind,
            reference: defect.reference.clone(),
            location: defect
                .location
                .as_ref()
                .map(|location| locator.locate(location)),
            existing_revisions: defect.existing_revisions.clone(),
            message: defect.message.clone(),
        }
    };

    let item_document = |(index, item): (usize, &Item)| -> ItemDocument {
        let cover_status = cover_status_of(item);
        ItemDocument {
            id: item.id.clone(),
            title: item.title.clone(),
            origin: item.origin.as_str(),
            tags: item.tags.clone(),
            location: locator.locate(&item.location),
            status: status_of(item),
            defective: !item.defects.is_empty(),
            deep_covered: item.deep_covered,
            needs: item
                .needs
                .iter()
                .map(|reference| NeedDocument {
                    reference: reference.clone(),
                    resolved_to: resolved_to(reference),
                })
                .collect(),
            covers: item
                .covers
                .iter()
                .map(|reference| CoverDocument {
                    reference: reference.clone(),
                    status: cover_status
                        .get(reference.as_str())
                        .copied()
                        .unwrap_or("valid"),
                })
                .collect(),
            forwards_to: item.forwards_to.clone(),
            forwarded_from: item_references(
                forwarded_from.get(&index).map(Vec::as_slice).unwrap_or(&[]),
            ),
            defects: item.defects.iter().map(defect_document).collect(),
            wanted_by: item_references(
                resolver
                    .wanted_by
                    .get(&index)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
            ),
        }
    };

    let forward_document = |forward: &Forward| -> ForwardDocument {
        ForwardDocument {
            from: forward.from.clone(),
            to: forward.to.clone(),
            location: locator.locate(&forward.location),
            effective: forward.effective,
            voided_by: if forward.effective {
                None
            } else {
                forward.voided_by
            },
        }
    };

    let mut item_documents: Vec<ItemDocument> =
        items.iter().enumerate().map(item_document).collect();
    item_documents.sort_by(|a, b| a.location.cmp(&b.location));
    let mut forward_documents: Vec<ForwardDocument> =
        forwards.iter().map(forward_document).collect();
    forward_documents.sort_by(|a, b| a.location.cmp(&b.location));
    let mut problem_documents: Vec<ProblemDocument> = problems
        .iter()
        .map(|problem| ProblemDocument {
            location: locator.locate(&problem.location),
            message: problem.message.clone(),
        })
        .collect();
    problem_documents.sort_by(|a, b| a.location.cmp(&b.location));

    ReportDocument {
        schema_version: SCHEMA_VERSION,
        flashtrace: version.to_string(),
        ok: is_clean(summary),
        items: item_documents,
        forwards: forward_documents,
        problems: problem_documents,
        // the counts are already in the document's key order
        summary: summary.clone(),
    }
}

/// the serialized document in its pinned shape: two-space indentation,
/// `": "` separators and the documented key order
pub fn serialize_report_document(document: &ReportDocument) -> String {
    serde_json::to_string_pretty(document).expect("the document serializes")
}

/// Build the JSON document, print it, and return the run verdict (true iff no
/// item is defective and no problem occurred - the same verdict, and exit
/// code, as the plain-text report).
pub fn report_json(
    items: &[Item],
    forwards: &[Forward],
    problems: &[Problem],
    cwd: &Path,
    version: &str,
) -> bool {
    let document = build_report_document(items, forwards, problems, cwd, version);
    print_document(&document);
    document.ok
}

/// Print the JSON document of a completed analysis.
pub(crate) fn report_analysis_json(analysis: &AnalysisResult, cwd: &Path, version: &str) {
    print_document(&build_analysis_document(analysis, cwd, version));
}

fn print_document(document: &ReportDocument) {
    crate::report::print_line(&serialize_report_document(document));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::{analyze, analyze_project};
    use crate::parse_code::parse_code;
    use crate::parse_markdown::parse_markdown;
    use crate::parsed_project::ParsedProject;

    // Analyze through the real parsers, so the shapes always match production.
    // Markdown lands in docs/spec.md, code in src/impl.js.
    fn analyze_sources(md: &[&str], code: &[&str]) -> AnalysisResult {
        let mut project = ParsedProject::default();
        project.add_source("docs/spec.md", &md.join("\n"));
        project.add_source("src/impl.js", &code.join("\n"));
        analyze_project(project)
    }

    // cwd is '' so the relative paths come out as the source names
    fn build(md: &[&str], code: &[&str]) -> ReportDocument {
        build_analysis_document(&analyze_sources(md, code), Path::new(""), "9.9.9")
    }

    fn item_of<'doc>(document: &'doc ReportDocument, id: &str) -> &'doc ItemDocument {
        document
            .items
            .iter()
            .find(|item| item.id == id)
            .expect("item exists")
    }

    #[test]
    fn document_envelope_ordering_and_a_resolved_need() {
        // given
        let md = ["`req:a#1`", "", "Needs: impl:a#1"];
        let code = ["// [impl:a#1]"];

        // when
        let document = build(&md, &code);

        // then
        assert_eq!(document.schema_version, 0);
        assert_eq!(document.flashtrace, "9.9.9");
        assert!(document.ok);
        assert!(document.forwards.is_empty());

        // items are sorted by file, then line, then character
        let ids: Vec<&str> = document.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["req:a#1", "impl:a#1"]);

        let req = item_of(&document, "req:a#1");
        assert_eq!(req.title, None);
        assert_eq!(req.origin, "spec");
        assert!(req.tags.is_empty());
        assert_eq!(
            req.location,
            LocationDocument {
                file: "docs/spec.md".to_string(),
                line: 1,
                character: 1
            }
        );
        assert_eq!(req.status, "deep-covered");
        assert!(!req.defective);
        assert!(req.deep_covered);
        assert_eq!(
            req.needs,
            [NeedDocument {
                reference: "impl:a#1".to_string(),
                resolved_to: vec!["impl:a#1".to_string()]
            }]
        );
        assert!(req.covers.is_empty());
        assert_eq!(req.forwards_to, None);
        assert!(req.forwarded_from.is_empty());
        assert!(req.defects.is_empty());
        assert!(req.wanted_by.is_empty());

        assert_eq!(document.summary.items, 2);
        assert_eq!(document.summary.spec_items, 1);
        assert_eq!(document.summary.code_items, 1);
        assert_eq!(document.summary.ok_items, 2);
        assert_eq!(document.summary.defective_items, 0);
        assert_eq!(document.summary.shallow_covered_items, 0);
        assert_eq!(document.summary.problems, 0);
    }

    #[test]
    fn a_wildcard_need_resolves_to_every_match_in_ascending_revision_order() {
        // given
        let md = ["`req:a#1`", "", "Needs: impl:a#2.x"];
        let code = ["// [impl:a#2.10]", "// [impl:a#2.2]"];

        // when
        let document = build(&md, &code);

        // then
        assert_eq!(
            item_of(&document, "req:a#1").needs,
            [NeedDocument {
                reference: "impl:a#2.x".to_string(),
                resolved_to: vec!["impl:a#2.2".to_string(), "impl:a#2.10".to_string()]
            }]
        );
    }

    #[test]
    fn an_uncovered_need_is_a_defect_carrying_the_revision_mismatch_data() {
        // given
        let md = ["`req:a#1`", "", "Needs: impl:a#2"];
        let code = ["// [impl:a#1]"];

        // when
        let document = build(&md, &code);

        // then
        let defect = &item_of(&document, "req:a#1").defects[0];
        assert_eq!(defect.kind, "uncovered-need");
        assert_eq!(defect.reference, "impl:a#2");
        assert_eq!(
            defect.existing_revisions.as_deref(),
            Some(["1".to_string()].as_slice())
        );
        assert!(
            defect
                .message
                .contains("revision mismatch: existing revision(s) of impl:a: 1")
        );
        assert_eq!(item_of(&document, "req:a#1").status, "defective");
    }

    #[test]
    fn existing_revisions_serialize_before_the_message() {
        // given
        let md = ["`req:a#1`", "", "Needs: impl:a#2"];
        let code = ["// [impl:a#1]"];
        let document = build(&md, &code);

        // when
        let serialized = serialize_report_document(&document);

        // then
        // existingRevisions sits before message, per the documented key order
        let revisions_at = serialized.find("\"existingRevisions\"").unwrap();
        assert!(serialized[revisions_at..].contains("\"message\""));
    }

    #[test]
    fn covers_entries_are_classified_valid_unwanted_or_orphaned() {
        // given
        let md = [
            "`req:cover#1`",
            "",
            "Covers: req:wants#1, req:nowant#1, req:gone#1",
            "",
            "`req:wants#1`",
            "",
            "Needs: req:cover#1",
            "",
            "`req:nowant#1`",
        ];

        // when
        let document = build(&md, &[]);

        // then
        let cover = item_of(&document, "req:cover#1");
        let statuses: Vec<(&str, &str)> = cover
            .covers
            .iter()
            .map(|entry| (entry.reference.as_str(), entry.status))
            .collect();
        assert_eq!(
            statuses,
            [
                ("req:wants#1", "valid"),
                ("req:nowant#1", "unwanted"),
                ("req:gone#1", "orphaned")
            ]
        );
        let mut kinds: Vec<&str> = cover.defects.iter().map(|defect| defect.kind).collect();
        kinds.sort_unstable();
        assert_eq!(kinds, ["orphaned-cover", "unwanted-cover"]);
    }

    #[test]
    fn defective_and_deep_covered_are_independent_of_each_other() {
        // given
        let md = [
            "`feat:x#1`",
            "",
            "`req:clean#1`",
            "",
            "Needs: impl:a#1",
            "",
            "Covers: feat:x#1",
            "",
            "`req:broken#1`",
            "",
            "Needs: dsn:z#1",
            "",
            "Covers: feat:x#1",
            "",
            "`dsn:z#1`",
            "",
            "Needs: impl:gone#1",
        ];
        let code = ["// [impl:a#1]"];

        // when
        let document = build(&md, &code);

        // then
        let clean = item_of(&document, "req:clean#1");
        let broken = item_of(&document, "req:broken#1");
        assert_eq!(clean.status, broken.status, "status collapses the two");
        assert_eq!(clean.status, "defective");
        assert!(clean.defective);
        assert!(clean.deep_covered); // fixing the cover leaves nothing below
        assert!(broken.defective);
        assert!(!broken.deep_covered); // dsn:z#1 is itself uncovered
    }

    #[test]
    fn defective_agrees_with_the_defects_array_on_every_item() {
        // given
        let md = ["`req:a#1`", "", "Needs: impl:gone#1", "", "`req:b#1`"];
        let code = ["// [impl:stray#1]"];

        // when
        let document = build(&md, &code);

        // then
        for item in &document.items {
            assert_eq!(
                item.defective,
                !item.defects.is_empty(),
                "{} disagrees",
                item.id
            );
        }
    }

    #[test]
    fn a_valid_cover_stays_valid_on_an_item_that_is_defective_for_another_reason() {
        // given
        // cover status is read off the defects, so an unrelated defect on the
        // same item must not colour it
        let md = [
            "`req:wants#1`",
            "",
            "Needs: req:a#1",
            "",
            "`req:a#1`",
            "",
            "Covers: req:wants#1, req:gone#1",
            "",
            "Needs: impl:missing#1",
        ];

        // when
        let document = build(&md, &[]);

        // then
        let item = item_of(&document, "req:a#1");
        let statuses: Vec<(&str, &str)> = item
            .covers
            .iter()
            .map(|entry| (entry.reference.as_str(), entry.status))
            .collect();
        assert_eq!(
            statuses,
            [("req:wants#1", "valid"), ("req:gone#1", "orphaned")]
        );
        let mut kinds: Vec<&str> = item.defects.iter().map(|defect| defect.kind).collect();
        kinds.sort_unstable();
        assert_eq!(kinds, ["orphaned-cover", "uncovered-need"]);
    }

    #[test]
    fn status_distinguishes_deep_covered_shallow_covered_and_defective() {
        // given
        // the chain below req:top#1 is broken
        let md = [
            "`req:top#1`",
            "",
            "Needs: req:mid#1",
            "",
            "`req:mid#1`",
            "",
            "Needs: impl:missing#1",
            "",
            "`req:leaf#1`",
        ];

        // when
        let document = build(&md, &[]);

        // then
        assert_eq!(item_of(&document, "req:top#1").status, "shallow-covered");
        assert_eq!(item_of(&document, "req:mid#1").status, "defective");
        assert_eq!(item_of(&document, "req:leaf#1").status, "deep-covered");
    }

    #[test]
    fn a_forwarding_source_still_has_its_covers_classified() {
        // given
        // forwarding excuses the source's needs but not its covers
        let md = [
            "`req:legacy#1`",
            "",
            "Covers: req:nowant#1",
            "",
            "`req:nowant#1`",
            "",
            "`dsn:b#1`",
            "",
            "`[req:legacy#1 --> dsn:b#1]`",
        ];

        // when
        let document = build(&md, &[]);

        // then
        let covers = &item_of(&document, "req:legacy#1").covers;
        assert_eq!(covers.len(), 1);
        assert_eq!(covers[0].reference, "req:nowant#1");
        assert_eq!(covers[0].status, "unwanted");
    }

    #[test]
    fn forwards_and_wanted_by_record_the_reverse_edges() {
        // given
        let md = [
            "`req:a#1`",
            "",
            "Needs: impl:a#1",
            "",
            "`req:legacy#1`",
            "",
            "`[req:legacy#1 --> req:a#1]`",
        ];
        let code = ["// [impl:a#1]"];

        // when
        let document = build(&md, &code);

        // then
        assert_eq!(document.forwards.len(), 1);
        let forward = &document.forwards[0];
        assert_eq!(
            (forward.from.as_str(), forward.to.as_str()),
            ("req:legacy#1", "req:a#1")
        );
        assert_eq!(
            forward.location,
            LocationDocument {
                file: "docs/spec.md".to_string(),
                line: 7,
                character: 1
            }
        );
        assert!(forward.effective);
        assert_eq!(forward.voided_by, None);

        // impl:a#1 is wanted by req:a#1; forwarding demand is not counted here
        assert_eq!(
            item_of(&document, "impl:a#1").wanted_by,
            [ItemReference {
                id: "req:a#1".to_string(),
                location: LocationDocument {
                    file: "docs/spec.md".to_string(),
                    line: 1,
                    character: 1
                }
            }]
        );
        assert!(item_of(&document, "req:a#1").wanted_by.is_empty());
        assert_eq!(item_of(&document, "req:a#1").forwards_to, None);
        assert_eq!(
            item_of(&document, "req:legacy#1").forwards_to.as_deref(),
            Some("req:a#1")
        );

        // the forwarding demand wantedBy leaves out shows up here instead
        assert_eq!(
            item_of(&document, "req:a#1").forwarded_from,
            [ItemReference {
                id: "req:legacy#1".to_string(),
                location: LocationDocument {
                    file: "docs/spec.md".to_string(),
                    line: 5,
                    character: 1
                }
            }]
        );
        assert!(item_of(&document, "req:legacy#1").forwarded_from.is_empty());
    }

    #[test]
    fn forwards_record_every_void_reason_and_mirror_forwards_to() {
        // given
        let md = [
            "`req:dup#1`",
            "",
            "`dsn:b#1`",
            "",
            "`dsn:c#1`",
            "",
            "`[req:dup#1 --> dsn:b#1]`",
            "`[req:dup#1 --> dsn:c#1]`",
            "",
            "`req:eta#1`",
            "",
            "`[req:eta#1 --> req:eta#1]`",
            "",
            "`[req:ghost#1 --> dsn:b#1]`",
        ];

        // when
        let document = build(&md, &[]);

        // then
        let reason = |from: &str, to: &str| {
            document
                .forwards
                .iter()
                .find(|forward| forward.from == from && forward.to == to)
                .unwrap()
        };
        assert!(reason("req:dup#1", "dsn:b#1").effective);
        assert_eq!(reason("req:dup#1", "dsn:b#1").voided_by, None);
        assert_eq!(reason("req:dup#1", "dsn:c#1").voided_by, Some("duplicate"));
        assert_eq!(reason("req:eta#1", "req:eta#1").voided_by, Some("cycle"));
        assert_eq!(
            reason("req:ghost#1", "dsn:b#1").voided_by,
            Some("missing-source")
        );
        // the effective declaration is the only one mirrored on the item
        assert_eq!(
            item_of(&document, "req:dup#1").forwards_to.as_deref(),
            Some("dsn:b#1")
        );
        // forwardedFrom lists only effective forwardings
        let from_b: Vec<&str> = item_of(&document, "dsn:b#1")
            .forwarded_from
            .iter()
            .map(|source| source.id.as_str())
            .collect();
        assert_eq!(from_b, ["req:dup#1"]);
        assert!(item_of(&document, "dsn:c#1").forwarded_from.is_empty());
    }

    #[test]
    fn a_forwarding_to_a_missing_target_contributes_no_forwarded_from_anywhere() {
        // given
        let md = ["`req:a#1`", "", "`[req:a#1 --> dsn:gone#1]`"];

        // when
        let document = build(&md, &[]);

        // then
        assert_eq!(
            item_of(&document, "req:a#1").forwards_to.as_deref(),
            Some("dsn:gone#1")
        );
        for item in &document.items {
            assert!(item.forwarded_from.is_empty());
        }
    }

    #[test]
    fn problems_are_reported_with_location_and_fail_the_run_without_any_defect() {
        // given
        let code = ["// [>>utest:a#1]"];

        // when
        let document = build(&[], &code);

        // then
        assert!(!document.ok);
        assert_eq!(
            document.problems,
            [ProblemDocument {
                location: LocationDocument {
                    file: "src/impl.js".to_string(),
                    line: 1,
                    character: 4
                },
                message: "need tag [>>utest:a#1] has no preceding item tag in this file"
                    .to_string(),
            }]
        );
        assert_eq!(document.summary.defective_items, 0);
        assert_eq!(document.summary.problems, 1);
    }

    // on Windows a backslash separates path segments; elsewhere it is part of
    // the file name
    #[test]
    fn a_backslash_becomes_a_forward_slash_only_where_it_is_a_separator() {
        // given
        let mut problems = Vec::new();
        let mut forwards = Vec::new();
        let items = parse_markdown(r"docs/we\ird.md", "`req:a#1`", &mut problems, &mut forwards);

        // when
        let document = build_report_document(&items, &forwards, &problems, Path::new(""), "9.9.9");

        // then
        let expected = if cfg!(windows) {
            "docs/we/ird.md"
        } else {
            r"docs/we\ird.md"
        };
        assert_eq!(document.items[0].location.file, expected);
    }

    #[test]
    fn building_the_document_twice_over_the_same_analysis_yields_the_same_bytes() {
        // given
        let md = [
            "`req:a#1`",
            "",
            "Needs: impl:a#2.x",
            "",
            "`req:b#1`",
            "",
            "Needs: impl:a#2.x",
        ];
        let code = ["// [impl:a#2.10]", "// [impl:a#2.2]"];
        let analysis = analyze_sources(&md, &code);

        // when
        let first = build_analysis_document(&analysis, Path::new(""), "9.9.9");
        let second = build_analysis_document(&analysis, Path::new(""), "9.9.9");

        // then
        assert_eq!(
            serialize_report_document(&first),
            serialize_report_document(&second)
        );
        // and the wildcard still resolves in ascending revision order both times
        for document in [&first, &second] {
            assert_eq!(
                item_of(document, "req:a#1").needs[0].resolved_to,
                ["impl:a#2.2", "impl:a#2.10"]
            );
        }
    }

    #[test]
    fn items_forwards_and_problems_are_sorted_by_file_line_character() {
        // given
        let md = [
            "`req:b#1`",
            "",
            "`req:a#1`",
            "",
            "`dsn:x#1`",
            "",
            "`dsn:y#1`",
            "",
            "`[req:b#1 --> dsn:x#1]`",
            "`[req:a#1 --> dsn:y#1]`",
        ];
        let code = ["// [>>utest:a#1] [>>utest:b#1]", "// [impl:c#1]"];
        let mut problems = Vec::new();
        let mut forwards = Vec::new();
        let mut items =
            parse_markdown("docs/spec.md", &md.join("\n"), &mut problems, &mut forwards);
        items.extend(parse_code(
            "src/impl.js",
            &code.join("\n"),
            &mut problems,
            &mut forwards,
        ));
        analyze(&mut items, &mut forwards, &mut problems);
        // hand everything over back to front: the order must come from the
        // document, not from the parsers
        items.reverse();
        forwards.reverse();
        problems.reverse();

        // when
        let document = build_report_document(&items, &forwards, &problems, Path::new(""), "9.9.9");

        // then
        // file first, then line - not id
        let item_locations: Vec<(&str, &str, usize)> = document
            .items
            .iter()
            .map(|item| {
                (
                    item.location.file.as_str(),
                    item.id.as_str(),
                    item.location.line,
                )
            })
            .collect();
        assert_eq!(
            item_locations,
            [
                ("docs/spec.md", "req:b#1", 1),
                ("docs/spec.md", "req:a#1", 3),
                ("docs/spec.md", "dsn:x#1", 5),
                ("docs/spec.md", "dsn:y#1", 7),
                ("src/impl.js", "impl:c#1", 2),
            ]
        );
        // lines compare as numbers: 9 before 10
        let forward_lines: Vec<usize> = document
            .forwards
            .iter()
            .map(|forward| forward.location.line)
            .collect();
        assert_eq!(forward_lines, [9, 10]);
        // the same line falls back to the character
        let problem_locations: Vec<(usize, usize)> = document
            .problems
            .iter()
            .map(|problem| (problem.location.line, problem.location.character))
            .collect();
        assert_eq!(problem_locations.len(), 2);
        assert_eq!(problem_locations[0].0, problem_locations[1].0);
        assert!(problem_locations[0].1 < problem_locations[1].1);
    }

    // the serialized shape is part of the format: two-space indentation,
    // `": "` separators and the documented key order
    #[test]
    fn serialization_keeps_the_documented_key_order_and_indentation() {
        // given
        let md = ["`req:a#1`", "", "Needs: impl:a#1"];
        let code = ["// [impl:a#1]"];
        let document = build(&md, &code);

        // when
        let serialized = serialize_report_document(&document);

        // then
        let expected_head = concat!(
            "{\n  \"schemaVersion\": 0,\n  \"flashtrace\": \"9.9.9\",\n",
            "  \"ok\": true,\n  \"items\": ["
        );
        assert!(serialized.starts_with(expected_head));
        assert!(serialized.ends_with('}'));
        // key order within an item document
        let item_keys = [
            "\"id\"",
            "\"title\"",
            "\"origin\"",
            "\"tags\"",
            "\"location\"",
            "\"status\"",
            "\"defective\"",
            "\"deepCovered\"",
            "\"needs\"",
            "\"covers\"",
            "\"forwardsTo\"",
            "\"forwardedFrom\"",
            "\"defects\"",
            "\"wantedBy\"",
        ];
        let mut position = serialized.find("\"items\"").unwrap();
        for key in item_keys {
            let found = serialized[position..].find(key).expect(key);
            position += found;
        }
        // file, line and character nest inside location, in that order
        assert!(serialized.contains(concat!(
            "      \"tags\": [],\n",
            "      \"location\": {\n",
            "        \"file\": \"docs/spec.md\",\n",
            "        \"line\": 1,\n",
            "        \"character\": 1\n",
            "      },\n",
            "      \"status\": "
        )));
    }

    // a defect nests a location exactly when it has one of its own; one
    // anchored at its item's location carries no location key at all
    #[test]
    fn a_defect_carries_a_nested_location_only_when_it_has_its_own() {
        // given
        let md = ["`req:a#1`", "", "Needs: not/valid, impl:gone#1"];

        // when
        let document = build(&md, &[]);

        // then
        let defects = &item_of(&document, "req:a#1").defects;
        let invalid = defects
            .iter()
            .find(|defect| defect.kind == "invalid-reference")
            .unwrap();
        assert_eq!(
            invalid.location,
            Some(LocationDocument {
                file: "docs/spec.md".to_string(),
                line: 3,
                character: 8
            })
        );
        let uncovered = defects
            .iter()
            .find(|defect| defect.kind == "uncovered-need")
            .unwrap();
        assert_eq!(uncovered.location, None);
    }

    #[test]
    fn a_defect_serializes_a_location_key_only_when_it_has_its_own() {
        // given
        let md = ["`req:a#1`", "", "Needs: not/valid, impl:gone#1"];
        let document = build(&md, &[]);

        // when
        let serialized = serialize_report_document(&document);

        // then
        assert!(serialized.contains(concat!(
            "          \"ref\": \"not/valid\",\n",
            "          \"location\": {\n",
            "            \"file\": \"docs/spec.md\",\n"
        )));
        assert!(serialized.contains(concat!(
            "          \"ref\": \"impl:gone#1\",\n",
            "          \"message\": "
        )));
    }

    // the document is UTF-8 with the minimal JSON escaping: `"` and `\`
    // escaped, the C0 controls as \b \t \n \f \r or lowercase \u00xx,
    // everything else - non-ASCII, U+2028/29, astral - raw
    #[test]
    fn string_escaping_is_the_json_minimum_with_non_ascii_raw() {
        // given
        let mut subject = String::new();
        for code in 0x00u32..=0x20 {
            subject.push(char::from_u32(code).unwrap());
        }
        subject.push_str("\"\\\u{e9}\u{2713}\u{fffd}\u{2028}\u{2029}\u{1f600}");
        let mut expected = String::from("\"");
        for code in 0x00u32..=0x1f {
            match code {
                0x08 => expected.push_str("\\b"),
                0x09 => expected.push_str("\\t"),
                0x0a => expected.push_str("\\n"),
                0x0c => expected.push_str("\\f"),
                0x0d => expected.push_str("\\r"),
                _ => expected.push_str(&format!("\\u{code:04x}")),
            }
        }
        expected.push(' ');
        expected.push_str("\\\"\\\\\u{e9}\u{2713}\u{fffd}\u{2028}\u{2029}\u{1f600}");
        expected.push('"');

        // when
        let serialized = serde_json::to_string(&subject).unwrap();

        // then
        assert_eq!(serialized, expected);
    }
}
