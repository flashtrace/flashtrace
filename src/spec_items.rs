/*
 * Item semantics shared by every specification format, independent of how a
 * format spells them. `KEYWORDS` is the keyword vocabulary ("Needs",
 * "Covers", "Tags") and `apply_keyword` folds a keyword's entries into an
 * item: Tags are taken verbatim, Needs and Covers are parsed as references
 * against the item stating them. How a format finds those entries - a
 * Markdown keyword line, a bullet list, a table column - stays in that
 * format's parser. `DESCRIPTION_KEYWORD` names the one keyword outside that
 * vocabulary: it states an item's single description, not a list of entries.
 */

use crate::defects::invalid_reference;
use crate::ids::{Item, parse_cover_entry, parse_need_entry};
use crate::location::Location;

// Bare words only: the Markdown parser interpolates these into a regex
// alternation unescaped, so a keyword must carry no regex metacharacters.
pub const KEYWORDS: [&str; 3] = ["Needs", "Covers", "Tags"];

// The keyword stating an item's description explicitly. Its text is one
// description rather than entries to merge, so it stays out of KEYWORDS - and
// with that out of keyword tables. A bare word, like the list keywords.
pub const DESCRIPTION_KEYWORD: &str = "Description";

/// is a piece of text one of the keywords, exactly?
pub fn is_keyword(text: &str) -> bool {
    KEYWORDS.contains(&text)
}

/// A keyword entry as a format's parser reads it: its text and its own
/// position, so an invalid one is flagged at its own spot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub value: String,
    pub line: usize,
    pub character: usize,
}

/// Fold a keyword's entries into the item stating them. `source` names where
/// the entries were read from - the keyword line's list or the table column
/// the cell sits in - so the defect message names the right spot. Needs and
/// Covers parse each entry as a reference against the item and flag an
/// invalid one as an item defect; Tags take the entry text verbatim, which is
/// never empty, so it is never flagged.
pub fn apply_keyword(item: &mut Item, keyword: &str, entries: &[Entry], file: &str, source: &str) {
    // The complete vocabulary-to-behaviour map: which item field a keyword's
    // entries fold into, and how each entry's text becomes the stored value.
    // A keyword in KEYWORDS must be routed here, before any entry is read -
    // failing loudly beats silently filing the entries under whichever field
    // a default would pick.
    enum Handler {
        Needs,
        Covers,
        Tags,
    }
    let handler = match keyword {
        "Needs" => Handler::Needs,
        "Covers" => Handler::Covers,
        "Tags" => Handler::Tags,
        _ => panic!("apply_keyword: no handling for keyword \"{keyword}\""),
    };
    for entry in entries {
        let parsed = match handler {
            Handler::Needs => parse_need_entry(&entry.value, &item.id),
            Handler::Covers => parse_cover_entry(&entry.value, &item.id),
            Handler::Tags => Some(entry.value.clone()),
        };
        match parsed {
            Some(value) => match handler {
                Handler::Needs => item.needs.push(value),
                Handler::Covers => item.covers.push(value),
                Handler::Tags => item.tags.push(value),
            },
            None => item.defects.push(invalid_reference(
                &entry.value,
                source,
                Location {
                    file: file.to_string(),
                    line: entry.line,
                    character: entry.character,
                },
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{Origin, new_item};

    fn item() -> Item {
        new_item("req:owner#1", Origin::Spec, "f.md", 1, 1)
    }

    fn entry(value: &str, line: usize, character: usize) -> Entry {
        Entry {
            value: value.to_string(),
            line,
            character,
        }
    }

    // A description is one text, not a list: it must never be routed through
    // the list machinery or head a keyword table column.
    #[test]
    fn the_description_keyword_is_not_a_list_keyword() {
        assert!(!is_keyword(DESCRIPTION_KEYWORD));
    }

    // KEYWORDS is the vocabulary, but apply_keyword still spells out each
    // keyword's behaviour; a keyword the vocabulary admits but no handler
    // routes must not slip in.
    #[test]
    fn apply_keyword_handles_every_keyword_in_the_vocabulary() {
        // given
        // dispatch happens before any entry is read, so empty entries
        // suffice: an unhandled keyword panics without needing valid IDs
        let entries: &[Entry] = &[];

        for keyword in KEYWORDS {
            // when
            apply_keyword(&mut item(), keyword, entries, "f.md", "test");

            // then
            // reaching this point means the keyword did not panic
        }
    }

    #[test]
    #[should_panic(expected = "no handling for keyword \"Blocks\"")]
    fn apply_keyword_panics_on_a_keyword_it_has_no_handling_for() {
        // given
        // a word outside KEYWORDS must fail loudly, never fall through to Covers
        let keyword = "Blocks";

        // when
        apply_keyword(&mut item(), keyword, &[], "f.md", "test");

        // then
        // the should_panic attribute asserts the panic message
    }

    #[test]
    fn tags_entries_are_taken_verbatim() {
        // given
        let mut item = item();
        let entry = entry("draft", 1, 1);

        // when
        apply_keyword(&mut item, "Tags", &[entry], "f.md", "test");

        // then
        assert_eq!(item.tags, ["draft"]);
    }

    // A verbatim keyword shares apply_keyword's reference loop, so a value
    // that looks like an invalid ID must still be stored, never flagged.
    #[test]
    fn tags_take_a_value_verbatim_without_validating_it_as_an_id() {
        // given
        let mut item = item();
        let entry = entry("not an id", 1, 1);

        // when
        apply_keyword(&mut item, "Tags", &[entry], "f.md", "test");

        // then
        assert_eq!(item.tags, ["not an id"]);
        assert!(item.defects.is_empty());
    }

    #[test]
    fn needs_and_covers_flag_an_invalid_entry_at_its_own_position() {
        // given
        let mut item = item();
        let entry = entry("not an id", 4, 9);

        // when
        apply_keyword(&mut item, "Needs", &[entry], "f.md", "the Needs list");

        // then
        assert!(item.needs.is_empty());
        assert_eq!(item.defects.len(), 1);
        assert_eq!(item.defects[0].kind, "invalid-reference");
        let location = item.defects[0].location.as_ref().unwrap();
        assert_eq!((location.line, location.character), (4, 9));
    }

    #[test]
    fn needs_and_covers_complete_against_the_stating_item() {
        // given
        let mut item = item();
        let need = entry("impl#2", 2, 1);
        let cover = entry("feat", 3, 1);

        // when
        apply_keyword(&mut item, "Needs", &[need], "f.md", "test");
        apply_keyword(&mut item, "Covers", &[cover], "f.md", "test");

        // then
        assert_eq!(item.needs, ["impl:owner#2"]);
        assert_eq!(item.covers, ["feat:owner#1"]);
    }
}
