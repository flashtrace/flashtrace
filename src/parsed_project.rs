/*
 * The parsed input files: loading them and selecting items by tag.
 *
 * Input files are UTF-8: a leading byte-order mark is ignored, and bytes
 * that do not decode become U+FFFD rather than failing the run - IDs are
 * ASCII, so a damaged line still traces where it can.
 */

use std::borrow::Cow;

use crate::defects::Problem;
use crate::errors::UsageError;
use crate::files::collect_files;
use crate::ids::{Forward, Item, Origin};
use crate::parse_code::parse_code;
use crate::parse_spec::spec_parser_for;
use crate::paths::extension_of;

/// Everything the input files declare, in file order, before any analysis.
pub(crate) struct ParsedProject {
    items: Vec<Item>,
    forwards: Vec<Forward>,
    problems: Vec<Problem>,
}

impl ParsedProject {
    /// Collect, read and parse every input file under the given paths.
    pub(crate) fn load(paths: &[String]) -> Result<Self, UsageError> {
        let mut project = Self {
            items: Vec::new(),
            forwards: Vec::new(),
            problems: Vec::new(),
        };
        for file in &collect_files(paths)? {
            let bytes = std::fs::read(file)
                .map_err(|error| UsageError(format!("cannot read {file}: {error}")))?;
            let text = decode(&bytes);
            let ext = extension_of(file);
            // a file has one role: its spec parser when the format has one, the
            // code tag scanner otherwise
            let parse = spec_parser_for(&ext).unwrap_or(parse_code as _);
            project.items.extend(parse(
                file,
                &text,
                &mut project.problems,
                &mut project.forwards,
            ));
        }
        Ok(project)
    }

    /// Keep the spec items carrying any of the tags, `_` standing for untagged
    /// ones. Code items, forwards and problems carry no tags and all stay.
    pub(crate) fn select_tags(&mut self, tags: &[String]) {
        let want_untagged = tags.iter().any(|tag| tag == "_");
        self.items.retain(|item| {
            item.origin == Origin::Code
                || item.tags.iter().any(|tag| tags.contains(tag))
                || (want_untagged && item.tags.is_empty())
        });
    }

    /// Hand the records over to the analysis. It refers to items by index, so
    /// this consumes the project: no selection can shift them afterwards.
    pub(crate) fn into_parts(self) -> (Vec<Item>, Vec<Forward>, Vec<Problem>) {
        (self.items, self.forwards, self.problems)
    }
}

// the text of an input file: UTF-8 decoded leniently (undecodable bytes
// become U+FFFD), with a leading byte-order mark dropped so line 1 starts at
// its first real character; valid UTF-8 is borrowed, not copied
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding_borrows_valid_text() {
        // given
        let bytes = "caf\u{e9} \u{1f600}\n".as_bytes();

        // when
        let text = decode(bytes);

        // then
        assert!(matches!(text, Cow::Borrowed("caf\u{e9} \u{1f600}\n")));
    }

    #[test]
    fn decoding_drops_only_the_first_of_two_leading_byte_order_marks() {
        // given
        let bytes = b"\xEF\xBB\xBF\xEF\xBB\xBFtext";

        // when
        let text = decode(bytes);

        // then
        assert_eq!(text, "\u{feff}text");
    }

    #[test]
    fn decoding_drops_the_byte_order_mark_before_undecodable_bytes() {
        // given
        let bytes = b"\xEF\xBB\xBF\xFFtext\xE2\x82";

        // when
        let text = decode(bytes);

        // then
        assert_eq!(text, "\u{fffd}text\u{fffd}");
    }
}
