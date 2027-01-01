/*
 * Item IDs:  <type>:[<group>/[<group>/...]]<name>#<revision>
 *   e.g.  req:auth/login#1   req:auth/session/login#1   impl:whatever-other-name#2
 *
 * A revision is one to three dot-separated non-negative integers (semver-style):
 * X, X.Y or X.Y.Z. No pre-release/build appendices; at most three layers.
 * Omitted layers are zero, as SemVer defines: 2.4 and 2.4.0 name the same
 * revision (see canonical_rev / rev_matches).
 *
 * The grammar admits ASCII digits only, so the expressions write `[0-9]`
 * rather than the Unicode-aware `\d`.
 */

use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::defects::Defect;
use crate::location::Location;

const SEGMENT_SRC: &str = "[A-Za-z][A-Za-z0-9_.-]*";
// concrete revision: X, X.Y or X.Y.Z (one to three numeric layers)
const REV_SRC: &str = r"[0-9]+(?:\.[0-9]+){0,2}";
// wildcard revision: zero to two leading numeric layers followed by a single
// trailing wildcard layer, written x or its alias * (x, 2.x, 2.3.x; *, 2.*,
// 2.3.*). The wildcard layer stands for that layer and every deeper one, so
// 2.x matches 2, 2.4 and 2.4.1 alike, and a bare x matches every revision.
const WILDCARD_SRC: &str = r"(?:[0-9]+\.){0,2}[x*]";

// a revision *reference* (used only in Needs): concrete or wildcard; the
// wildcard alternative comes first so 2.x is not read as the concrete 2
fn rev_ref_src() -> String {
    format!("(?:{WILDCARD_SRC}|{REV_SRC})")
}

static REV_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("^{REV_SRC}$")).unwrap());

static REV_REF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^{}$", rev_ref_src())).unwrap());

pub fn id_src() -> String {
    format!(r"([A-Za-z]+):(?:((?:{SEGMENT_SRC}/)*{SEGMENT_SRC})/)?({SEGMENT_SRC})#({REV_SRC})")
}

pub static ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^{}$", id_src())).unwrap());

// A need/cover reference completes into a full ID against the item that states
// it. Beyond a full ID it may drop the [group/]name, the revision, or both, and
// each dropped part is taken from that stating item (resolve_ref):
//   impl:auth/login#2  full ID - nothing to complete
//   impl:auth/login    name given, revision from the stating item
//   impl#2             revision given, [group/]name from the stating item
//   impl               type only, [group/]name and revision both taken
// The revision may be a wildcard here (rev_ref_src), as needs may demand a
// range. Captures: type, optional [group/]name, optional revision. Definitions,
// forwarding and the source anchor of a code need tag stay full IDs (id_src).
fn path_src() -> String {
    format!("(?:{SEGMENT_SRC}/)*{SEGMENT_SRC}")
}

pub fn ref_src() -> String {
    let path = path_src();
    let rev = rev_ref_src();
    format!("([A-Za-z]+)(?::({path}))?(?:#({rev}))?")
}

pub static REF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^{}$", ref_src())).unwrap());

// Like ref_src but a given revision must be concrete - Covers never take a
// wildcard. An omitted name or revision still completes from the stating item
// (whose revision is always concrete).
pub static COVER_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    let path = path_src();
    Regex::new(&format!("^([A-Za-z]+)(?::({path}))?(?:#({REV_SRC}))?$")).unwrap()
});

// Forwarding tag: [<source-id> --> <target-id>], spaces optional.
// Contains two id_src captures (4 groups each); make_forward turns a match
// into a forwarding record given the index of the first captured group.
pub fn forward_src() -> String {
    let id = id_src();
    format!(r"\[\s*{id}\s*-->\s*{id}\s*\]")
}

pub fn make_id(id_type: &str, group: Option<&str>, name: &str, rev: &str) -> String {
    match group {
        Some(group) => format!("{id_type}:{group}/{name}#{rev}"),
        None => format!("{id_type}:{name}#{rev}"),
    }
}

/// A forwarding declaration `[<source-id> --> <target-id>]` at its location.
/// `effective` and `voided_by` stay unset until the analysis decides them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    pub from: String,
    pub to: String,
    pub location: Location,
    pub effective: bool,
    pub voided_by: Option<&'static str>,
}

pub fn make_forward(
    m: &Captures<'_>,
    base: usize,
    file: &str,
    line: usize,
    character: usize,
) -> Forward {
    let capture = |index: usize| m.get(base + index).map(|group| group.as_str());
    Forward {
        from: make_id(
            capture(0).unwrap(),
            capture(1),
            capture(2).unwrap(),
            capture(3).unwrap(),
        ),
        to: make_id(
            capture(4).unwrap(),
            capture(5),
            capture(6).unwrap(),
            capture(7).unwrap(),
        ),
        location: Location {
            file: file.to_string(),
            line,
            character,
        },
        effective: true,
        voided_by: None,
    }
}

pub fn key_of(id: &str) -> &str {
    &id[..id.rfind('#').expect("an ID carries a revision")]
}

pub fn rev_of(id: &str) -> &str {
    &id[id.rfind('#').expect("an ID carries a revision") + 1..]
}

// the [group/[group/]]name part of an ID, between the type and the revision
fn path_of(id: &str) -> &str {
    &id[id.find(':').expect("an ID carries a type") + 1
        ..id.rfind('#').expect("an ID carries a revision")]
}

// Complete a reference (type, and an optionally omitted [group/]name and
// revision) into a full ID against owner_id, the item that states it: a
// missing name or revision is taken from owner_id. Its revision is always
// concrete, so a completed revision is concrete too.
pub fn resolve_ref(id_type: &str, path: Option<&str>, rev: Option<&str>, owner_id: &str) -> String {
    let path = path.unwrap_or_else(|| path_of(owner_id));
    let rev = rev.unwrap_or_else(|| rev_of(owner_id));
    format!("{id_type}:{path}#{rev}")
}

// a revision layer with its leading zeros dropped
fn canonical_layer(layer: &str) -> &str {
    let stripped = layer.trim_start_matches('0');
    if stripped.is_empty() { "0" } else { stripped }
}

// the three layers of a concrete revision in canonical form, omitted ones zero
fn canonical_layers(rev: &str) -> [&str; 3] {
    let mut layers = ["0"; 3];
    for (canonical, layer) in layers.iter_mut().zip(rev.split('.')) {
        *canonical = canonical_layer(layer);
    }
    layers
}

/// Canonical form of a concrete revision: exactly three layers, leading zeros
/// dropped - the SemVer identity under which 2.4, 2.4.0 and 2.04 are all
/// 2.4.0. Not defined for wildcard revisions (a wildcard layer is no number).
pub fn canonical_rev(rev: &str) -> String {
    canonical_layers(rev).join(".")
}

/// Canonical form of a concrete ID: its revision in canonical form. Exact-ID
/// bookkeeping (definitions, needs, covers, forwarding) keys on this form so
/// SemVer-equal revisions meet; the raw ID as written is kept for display.
pub fn canonical_id(id: &str) -> String {
    let key = key_of(id);
    let rev = canonical_rev(rev_of(id));
    format!("{key}#{rev}")
}

// two canonical layers compared as the numbers they spell: with leading zeros
// gone, the longer number is the larger and equal lengths compare bytewise
fn compare_layer(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// Order two concrete revisions: compare their canonical three-layer forms
/// numerically, layer by layer; SemVer-equal revisions compare equal.
pub fn compare_rev(a: &str, b: &str) -> Ordering {
    canonical_layers(a)
        .into_iter()
        .zip(canonical_layers(b))
        .map(|(layer_a, layer_b)| compare_layer(layer_a, layer_b))
        .find(|ordering| ordering.is_ne())
        .unwrap_or(Ordering::Equal)
}

fn is_wildcard_layer(layer: &str) -> bool {
    layer == "x" || layer == "*"
}

/// Does a revision carry a wildcard layer (and is thus a range, not a
/// concrete revision)? Concrete revisions are digits and dots only.
pub fn is_wildcard_rev(rev: &str) -> bool {
    rev.contains(['x', '*'])
}

/// Does a (possibly wildcard) revision pattern match a concrete revision?
/// Both sides are taken to their three-layer form: omitted concrete layers
/// are zero (3.7 matches 3.7.0), and a pattern's trailing wildcard layer
/// extends over the remaining layers (2.x matches 2, 2.4 and 2.4.1; x and *
/// match every revision). Each wildcard layer matches any number; numeric
/// layers must be numerically equal.
pub fn rev_matches(pattern: &str, concrete: &str) -> bool {
    let mut pattern_layers = pattern.split('.');
    for concrete_layer in canonical_layers(concrete) {
        let pattern_layer = pattern_layers.next().unwrap_or("0");
        if is_wildcard_layer(pattern_layer) {
            return true;
        }
        if compare_layer(canonical_layer(pattern_layer), concrete_layer).is_ne() {
            return false;
        }
    }
    true
}

/// A concrete revision, checked against the grammar. Equality, hash and order
/// follow the numbers (2.04 equals 2.4.0, 2.9 sorts before 2.10); `spelling`
/// is the revision as written.
#[derive(Debug, Clone)]
pub struct Revision {
    spelling: String,
}

impl Revision {
    /// None when the text is not a concrete revision
    pub fn parse(text: &str) -> Option<Self> {
        REV_RE.is_match(text).then(|| Revision {
            spelling: text.to_string(),
        })
    }

    pub fn spelling(&self) -> &str {
        &self.spelling
    }
}

impl PartialEq for Revision {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Revision {}

impl Hash for Revision {
    fn hash<H: Hasher>(&self, state: &mut H) {
        canonical_layers(&self.spelling).hash(state);
    }
}

impl PartialOrd for Revision {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Revision {
    fn cmp(&self, other: &Self) -> Ordering {
        compare_rev(&self.spelling, &other.spelling)
    }
}

/// A revision as a need may demand it, checked against the grammar: concrete,
/// or numeric layers followed by one trailing wildcard layer (x or *).
#[derive(Debug, Clone)]
pub struct RevisionPattern {
    spelling: String,
}

impl RevisionPattern {
    /// None when the text is neither a concrete nor a wildcard revision
    pub fn parse(text: &str) -> Option<Self> {
        REV_REF_RE.is_match(text).then(|| RevisionPattern {
            spelling: text.to_string(),
        })
    }

    /// Does the pattern admit this revision? See rev_matches.
    pub fn matches(&self, revision: &Revision) -> bool {
        rev_matches(&self.spelling, &revision.spelling)
    }
}

/// Does a (possibly wildcard) need ID match a concrete item ID? Everything up
/// to the revision must be identical; the revisions are compared with
/// rev_matches.
pub fn id_matches(need: &str, id: &str) -> bool {
    key_of(need) == key_of(id) && rev_matches(rev_of(need), rev_of(id))
}

/// A need reference (Markdown Needs, the target of a code need tag): a full
/// ID, a wildcard revision (2.x), or a short form completed from owner_id,
/// the item stating it - see ref_src. Returns the full ID, or None when the
/// text is not a valid reference.
pub fn parse_need_entry(raw: &str, owner_id: &str) -> Option<String> {
    let cleaned = raw.replace('`', "");
    let cleaned = cleaned.trim();
    REF_RE.captures(cleaned).map(|m| {
        resolve_ref(
            m.get(1).unwrap().as_str(),
            m.get(2).map(|group| group.as_str()),
            m.get(3).map(|group| group.as_str()),
            owner_id,
        )
    })
}

/// A cover reference: like a need, but a given revision must be concrete
/// (Covers never take a wildcard). An omitted name or revision still
/// completes from owner_id just the same.
pub fn parse_cover_entry(raw: &str, owner_id: &str) -> Option<String> {
    let cleaned = raw.replace('`', "");
    let cleaned = cleaned.trim();
    COVER_REF_RE.captures(cleaned).map(|m| {
        resolve_ref(
            m.get(1).unwrap().as_str(),
            m.get(2).map(|group| group.as_str()),
            m.get(3).map(|group| group.as_str()),
            owner_id,
        )
    })
}

/// Where an item was defined: in a specification or in code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Spec,
    Code,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Spec => "spec",
            Origin::Code => "code",
        }
    }
}

/// A traced item as the parsers build it and the analysis annotates it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub key: String,
    pub revision: String,
    /// the SemVer-equal identity every exact-ID lookup keys on
    pub canonical_id: String,
    pub origin: Origin,
    /// where the defining construct starts: its 1-based column is that of
    /// the construct's first character
    pub location: Location,
    pub title: Option<String>,
    pub description: Vec<String>,
    pub needs: Vec<String>,
    pub covers: Vec<String>,
    pub tags: Vec<String>,
    pub defects: Vec<Defect>,
    /// effective forwarding target, set by the analysis
    pub forwards_to: Option<String>,
    /// deep-coverage verdict, set by the analysis: all needs exist and are
    /// themselves deep-covered
    pub deep_covered: bool,
}

pub fn new_item(id: &str, origin: Origin, file: &str, line: usize, character: usize) -> Item {
    Item {
        id: id.to_string(),
        key: key_of(id).to_string(),
        revision: rev_of(id).to_string(),
        canonical_id: canonical_id(id),
        origin,
        location: Location {
            file: file.to_string(),
            line,
            character,
        },
        title: None,
        description: Vec::new(),
        needs: Vec::new(),
        covers: Vec::new(),
        tags: Vec::new(),
        defects: Vec::new(),
        forwards_to: None,
        deep_covered: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn canonical_rev_pads_omitted_layers_with_zeros() {
        // given
        // (rev, expected)
        let cases = [("2", "2.0.0"), ("2.4", "2.4.0"), ("2.4.1", "2.4.1")];

        for (rev, expected) in cases {
            // when
            let canonical = canonical_rev(rev);

            // then
            assert_eq!(canonical, expected, "{rev}");
        }
    }

    #[test]
    fn canonical_rev_drops_leading_zeros_per_layer() {
        // given
        let rev = "02.04.010";

        // when
        let canonical = canonical_rev(rev);

        // then
        assert_eq!(canonical, "2.4.10");
    }

    #[test]
    fn canonical_id_canonicalizes_only_the_revision() {
        // given
        let id = "req:auth/login#2.4";

        // when
        let canonical = canonical_id(id);

        // then
        assert_eq!(canonical, "req:auth/login#2.4.0");
    }

    #[test]
    fn rev_matches_treats_semver_equal_revisions_as_equal() {
        // given
        // (pattern, rev, expected)
        let cases = [
            ("3.7", "3.7.0", true),
            ("3.7.0", "3.7", true),
            ("1", "1.0.0", true),
            ("3.7", "3.7.1", false),
        ];

        for (pattern, rev, expected) in cases {
            // when
            let matches = rev_matches(pattern, rev);

            // then
            assert_eq!(matches, expected, "{pattern} ~ {rev}");
        }
    }

    #[test]
    fn a_trailing_wildcard_extends_over_the_deeper_layers() {
        // given
        // (pattern, rev, expected)
        let cases = [
            ("2.x", "2", true),
            ("2.x", "2.4", true),
            ("2.x", "2.4.1", true),
            ("2.x", "3.0", false),
            ("2.3.x", "2.3.7", true),
            ("2.3.x", "2.3", true),
            ("2.3.x", "2.4.0", false),
        ];

        for (pattern, rev, expected) in cases {
            // when
            let matches = rev_matches(pattern, rev);

            // then
            assert_eq!(matches, expected, "{pattern} ~ {rev}");
        }
    }

    #[test]
    fn x_and_its_alias_star_match_every_revision() {
        // given
        // (pattern, rev, expected)
        let mut cases = Vec::new();
        for pattern in ["x", "*"] {
            for rev in ["2", "4.1", "3.0.9"] {
                cases.push((pattern, rev, true));
            }
        }
        cases.push(("5.*", "5.9.2", true));
        cases.push(("5.*", "6", false));

        for (pattern, rev, expected) in cases {
            // when
            let matches = rev_matches(pattern, rev);

            // then
            assert_eq!(matches, expected, "{pattern} ~ {rev}");
        }
    }

    #[test]
    fn is_wildcard_rev_recognizes_x_and_star_layers() {
        // given
        // (rev, expected)
        let cases = [("2.x", true), ("2.*", true), ("*", true), ("2.4.0", false)];

        for (rev, expected) in cases {
            // when
            let is_wildcard = is_wildcard_rev(rev);

            // then
            assert_eq!(is_wildcard, expected, "{rev}");
        }
    }

    #[test]
    fn compare_rev_orders_semver_equal_revisions_as_equal() {
        // given
        // (left, right, expected)
        let cases = [
            ("2.4", "2.4.0", Ordering::Equal),
            ("2.9", "2.10", Ordering::Less),
            ("2.4.1", "2.4", Ordering::Greater),
        ];

        for (left, right, expected) in cases {
            // when
            let ordering = compare_rev(left, right);

            // then
            assert_eq!(ordering, expected, "{left} <> {right}");
        }
    }

    #[test]
    fn a_revision_is_found_under_an_equal_spelling_and_keeps_its_own() {
        // given
        let written = Revision::parse("2.04").unwrap();
        let revisions = HashMap::from([(written, "found")]);

        // when
        let entry = revisions.get_key_value(&Revision::parse("2.4.0").unwrap());

        // then
        let (revision, value) = entry.unwrap();
        assert_eq!(*value, "found");
        assert_eq!(revision.spelling(), "2.04");
    }

    #[test]
    fn revisions_sort_by_number() {
        // given
        let beyond_integers = format!("2.1{}", "0".repeat(60));
        let mut revisions: Vec<Revision> = [&beyond_integers, "2.10", "2.9", "10", "2.09.1"]
            .into_iter()
            .map(|text| Revision::parse(text).unwrap())
            .collect();

        // when
        revisions.sort();

        // then
        let spellings: Vec<&str> = revisions.iter().map(Revision::spelling).collect();
        assert_eq!(spellings, ["2.9", "2.09.1", "2.10", &beyond_integers, "10"]);
    }

    #[test]
    fn very_long_layers_differing_in_the_last_digit_are_different_revisions() {
        // given
        let digits = "9".repeat(60);
        let lower = Revision::parse(&format!("{digits}8")).unwrap();
        let higher = Revision::parse(&format!("{digits}9")).unwrap();

        // when
        let ordering = lower.cmp(&higher);

        // then
        assert_eq!(ordering, Ordering::Less);
    }

    #[test]
    fn a_revision_pattern_matches_by_number() {
        // given
        // (pattern, revision, expected)
        let cases = [
            ("x", "0", true),
            ("*", "3.0.9", true),
            ("02.*", "2.4.1", true),
            ("02.*", "20.4", false),
            ("2.3.x", "2.03", true),
            ("2.3.x", "2.4", false),
            ("2.04", "2.4.0", true),
            ("2.04", "2.4.1", false),
        ];

        for (pattern, revision, expected) in cases {
            let parsed_pattern = RevisionPattern::parse(pattern).unwrap();
            let parsed_revision = Revision::parse(revision).unwrap();

            // when
            let matches = parsed_pattern.matches(&parsed_revision);

            // then
            assert_eq!(matches, expected, "{pattern} ~ {revision}");
        }
    }

    #[test]
    fn malformed_revision_patterns_are_rejected() {
        // given
        let texts = ["", "x.2", "1.x.2", "1.2.3.4", "1.2.3.x", "2.", "v2", "2\n"];

        for text in texts {
            // when
            let parsed = RevisionPattern::parse(text);

            // then
            assert!(parsed.is_none(), "{text:?}");
        }
    }

    #[test]
    fn malformed_and_wildcard_texts_are_no_concrete_revisions() {
        // given
        let texts = ["", "x", "2.*", "1.2.3.4", "2.", "\u{0662}"];

        for text in texts {
            // when
            let parsed = Revision::parse(text);

            // then
            assert!(parsed.is_none(), "{text:?}");
        }
    }

    #[test]
    fn parse_need_entry_accepts_the_wildcard_shapes() {
        // given
        let revs = ["x", "*", "2.x", "2.*", "2.3.x", "2.3.*"];

        for rev in revs {
            let reference = format!("impl:a#{rev}");

            // when
            let parsed = parse_need_entry(&reference, "req:owner#1");

            // then
            assert_eq!(parsed.as_deref(), Some(reference.as_str()), "{rev}");
        }
    }

    #[test]
    fn parse_cover_entry_rejects_the_wildcard_shapes() {
        // given
        let revs = ["x", "*", "2.x", "2.*", "2.3.x", "2.3.*"];

        for rev in revs {
            // when
            let parsed = parse_cover_entry(&format!("impl:a#{rev}"), "req:owner#1");

            // then
            assert_eq!(parsed, None, "{rev}");
        }
    }

    // regression test: 2.x.y, x.y and x.y.z were valid wildcard revisions
    // before the wildcard rework in PR #63 dropped them for the single
    // trailing wildcard layer - they must stay rejected, not quietly become
    // revisions again
    #[test]
    fn the_dropped_multi_wildcard_shapes_are_no_revisions() {
        // given
        let revs = ["2.x.y", "x.y", "x.y.z", "2.x.x", "x.2"];

        for rev in revs {
            // when
            let parsed = parse_need_entry(&format!("impl:a#{rev}"), "req:owner#1");

            // then
            assert_eq!(parsed, None, "{rev}");
        }
    }

    #[test]
    fn references_complete_from_the_stating_item() {
        // given
        // (entry, owner, expected)
        let cases = [
            (
                "impl:auth/login#2",
                "req:owner#1",
                Some("impl:auth/login#2"),
            ),
            (
                "impl:auth/login",
                "req:auth/owner#3",
                Some("impl:auth/login#3"),
            ),
            ("impl#2", "req:auth/owner#1", Some("impl:auth/owner#2")),
            ("impl", "req:auth/owner#1.2", Some("impl:auth/owner#1.2")),
            ("`impl#2`", "req:owner#1", Some("impl:owner#2")),
            ("not an id", "req:owner#1", None),
        ];

        for (entry, owner, expected) in cases {
            // when
            let parsed = parse_need_entry(entry, owner);

            // then
            assert_eq!(parsed.as_deref(), expected, "{entry} stated by {owner}");
        }
    }

    #[test]
    fn new_item_derives_key_revision_and_canonical_id() {
        // given
        let id = "req:auth/login#2.4";

        // when
        let item = new_item(id, Origin::Spec, "spec.md", 3, 1);

        // then
        assert_eq!(item.key, "req:auth/login");
        assert_eq!(item.revision, "2.4");
        assert_eq!(item.canonical_id, "req:auth/login#2.4.0");
        assert_eq!(item.origin, Origin::Spec);
        assert_eq!(item.title, None);
        assert_eq!(item.forwards_to, None);
    }

    #[test]
    fn make_forward_reads_both_ids_off_a_forwarding_match() {
        // given
        let forward_re = Regex::new(&forward_src()).unwrap();
        let m = forward_re.captures("[ req:auth/a#1 --> dsn:b#2 ]").unwrap();

        // when
        let forward = make_forward(&m, 1, "spec.md", 7, 3);

        // then
        assert_eq!(forward.from, "req:auth/a#1");
        assert_eq!(forward.to, "dsn:b#2");
        assert_eq!(
            forward.location,
            Location {
                file: "spec.md".to_string(),
                line: 7,
                character: 3,
            }
        );
    }
}
