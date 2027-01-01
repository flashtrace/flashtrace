/*
 * Markdown block structure, as far as it decides where a fenced code block
 * begins and ends (CommonMark):
 *   - A block quote or list item is a container. A block inside it ends with
 *     it, and indentation counts from the container's content column.
 *   - A paragraph may go on, unindented, below its container ("lazily").
 *   - No fence opens inside an HTML block, and no HTML block inside a fence.
 *
 * Columns are 0-based and count from the start of the line, a tab reaching to
 * the next multiple of four, so a tab may span a container's edge without
 * special treatment. A list item keeps the width of its indentation instead:
 * the block quote around it may start at another column on every line.
 */

use std::sync::LazyLock;

use regex::Regex;

// Where a line lies in the block structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineContext {
    TopLevel,
    // in a block quote, a list item or an HTML block; an HTML block that ends
    // on its first line does not count, so outside a container it is TopLevel
    Nested,
    // in a fenced code block, the fences included
    FencedCode,
}

// from this indentation on, a line is indented code or continues a paragraph
const CODE_INDENTATION: usize = 4;
const WHITESPACE: [char; 2] = [' ', '\t'];

// the HTML blocks that end at a marker rather than at a blank line
static RAW_ELEMENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^<(?:pre|script|style|textarea)(?:[ \t>]|$)").unwrap());
static DECLARATION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new("^<![A-Za-z]").unwrap());
static BLOCK_ELEMENT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^</?(?:address|article|aside|base|basefont|blockquote|body|caption|center|col|",
        r"colgroup|dd|details|dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|",
        r"frameset|h[1-6]|head|header|hr|html|iframe|legend|li|link|main|menu|menuitem|nav|",
        r"noframes|ol|optgroup|option|p|param|search|section|summary|table|tbody|td|tfoot|th|",
        r"thead|title|tr|track|ul)(?:[ \t]|/?>|$)",
    ))
    .unwrap()
});
// a line holding one complete opening or closing tag and nothing else
static LONE_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    let attribute =
        r#"[ \t]+[A-Za-z_:][\w.:-]*(?:[ \t]*=[ \t]*(?:[^ \t"'=<>`]+|'[^']*'|"[^"]*"))?"#;
    let name = "[A-Za-z][A-Za-z0-9-]*";
    Regex::new(&format!(
        r"^<(?:{name}(?:{attribute})*[ \t]*/?|/{name}[ \t]*)>[ \t]*$"
    ))
    .unwrap()
});

enum Container {
    Quote,
    // how far its content is indented from that of the container around it
    ListItem(usize),
}

#[derive(Clone, Copy)]
enum Block {
    Fence { marker: char, length: usize },
    // the markers that end it; none: it ends at a blank line
    Html(&'static [&'static str]),
}

// The part of a line that is still to be read.
struct Cursor<'a> {
    text: &'a str, // starts at a non-blank character, or is empty
    column: usize, // of the start of `text`
    base: usize,   // the content column of the innermost container
    // the marker entered last; if the same one follows, the rest of the line is
    // known not to be a thematic break, and scanning it again for every marker
    // would take quadratic time
    marker: Option<char>,
}

impl<'a> Cursor<'a> {
    fn new(line: &'a str) -> Self {
        let mut cursor = Cursor {
            text: line,
            column: 0,
            base: 0,
            marker: None,
        };
        cursor.skip(0);
        cursor
    }

    // step over `length` one-byte characters and the whitespace behind them
    fn skip(&mut self, length: usize) {
        self.column += length;
        let rest = &self.text[length..];
        self.text = rest.trim_start_matches(WHITESPACE);
        for byte in rest[..rest.len() - self.text.len()].bytes() {
            self.column += if byte == b'\t' {
                4 - self.column % 4
            } else {
                1
            };
        }
    }

    fn is_indented_code(&self) -> bool {
        self.column >= self.base + CODE_INDENTATION
    }

    fn enter_quote(&mut self) -> bool {
        if self.is_indented_code() || !self.text.starts_with('>') {
            return false;
        }
        let after_marker = self.column + 1;
        self.skip(1);
        self.base = self.column.min(after_marker + 1);
        self.marker = Some('>');
        true
    }

    // An item that interrupts a paragraph must have content and, if numbered,
    // start at 1.
    fn enter_list_item(&mut self, interrupts_paragraph: bool) -> bool {
        if self.is_indented_code() {
            return false;
        }
        let digits = self.text.bytes().take_while(u8::is_ascii_digit).count();
        let marker = self.text[digits..].chars().next();
        let is_marker = match digits {
            0 => matches!(marker, Some('-' | '*' | '+')),
            1..=9 => matches!(marker, Some('.' | ')')),
            _ => false,
        };
        if !is_marker || (marker != self.marker && is_thematic_break(self.text)) {
            return false;
        }
        let content = &self.text[digits + 1..];
        let is_empty = content.trim_start_matches(WHITESPACE).is_empty();
        let is_first = digits == 0 || self.text[..digits].parse() == Ok(1);
        if !(is_empty || content.starts_with(WHITESPACE))
            || (interrupts_paragraph && (is_empty || !is_first))
        {
            return false;
        }
        let after_marker = self.column + digits + 1;
        self.skip(digits + 1);
        // content further away is indented code, one space behind the marker
        self.base = if is_empty || self.column > after_marker + CODE_INDENTATION {
            after_marker + 1
        } else {
            self.column
        };
        self.marker = marker;
        true
    }
}

// The marker character, its count and the text behind it when `text` has the
// shape of a code fence: three or more backticks or tildes. Backticks behind a
// backtick run make it inline code.
fn code_fence(text: &str) -> Option<(char, usize, &str)> {
    let marker = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = text.trim_start_matches(marker);
    let length = text.len() - info.len(); // both markers are one byte long
    let is_fence = length >= 3 && !(marker == '`' && info.contains('`'));
    is_fence.then_some((marker, length, info))
}

fn is_thematic_break(text: &str) -> bool {
    ['-', '*', '_'].into_iter().any(|marker| {
        text.trim_start_matches([marker, ' ', '\t']).is_empty() && text.matches(marker).count() >= 3
    })
}

fn is_atx_heading(text: &str) -> bool {
    let title = text.trim_start_matches('#');
    (1..=6).contains(&(text.len() - title.len()))
        && (title.is_empty() || title.starts_with(WHITESPACE))
}

fn is_setext_underline(text: &str) -> bool {
    let run = text.trim_end_matches(WHITESPACE);
    run.starts_with(['=', '-']) && run.bytes().all(|byte| byte == run.as_bytes()[0])
}

// The end markers of the HTML block `text` opens, if it opens one. A lone tag
// that is not block-level cannot interrupt a paragraph.
fn html_block(text: &str, interrupts_paragraph: bool) -> Option<&'static [&'static str]> {
    if !text.starts_with('<') {
        None
    } else if RAW_ELEMENT_RE.is_match(text) {
        Some(&["</pre>", "</script>", "</style>", "</textarea>"])
    } else if text.starts_with("<!--") {
        Some(&["-->"])
    } else if text.starts_with("<?") {
        Some(&["?>"])
    } else if text.starts_with("<![CDATA[") {
        Some(&["]]>"])
    } else if DECLARATION_RE.is_match(text) {
        Some(&[">"])
    } else if BLOCK_ELEMENT_RE.is_match(text)
        || (!interrupts_paragraph && LONE_TAG_RE.is_match(text))
    {
        Some(&[])
    } else {
        None
    }
}

fn ends_html_block(text: &str, end_markers: &[&str]) -> bool {
    if end_markers.is_empty() {
        return text.is_empty();
    }
    let text = text.to_ascii_lowercase();
    end_markers.iter().any(|marker| text.contains(marker))
}

#[derive(Default)]
struct BlockTracker {
    containers: Vec<Container>,
    block: Option<Block>, // always inside the innermost container
    in_paragraph: bool,
    // the previous line is a list marker without content; a blank line now
    // ends that item
    after_bare_marker: bool,
    after_blank_line: bool,
}

impl BlockTracker {
    fn context(&self) -> LineContext {
        if self.containers.is_empty() {
            LineContext::TopLevel
        } else {
            LineContext::Nested
        }
    }

    // how many of the open containers the line continues
    fn continued_containers(&self, cursor: &mut Cursor) -> usize {
        if self.after_blank_line && cursor.text.is_empty() {
            // the blank line before has ended all that a blank line can end
            return self.containers.len();
        }
        for (depth, container) in self.containers.iter().enumerate() {
            let continues = match container {
                Container::Quote => cursor.enter_quote(),
                Container::ListItem(_) if cursor.text.is_empty() => {
                    !self.after_bare_marker || depth + 1 < self.containers.len()
                }
                Container::ListItem(width) => {
                    let content = cursor.base + width;
                    let continues = cursor.column >= content;
                    if continues {
                        cursor.base = content;
                    }
                    continues
                }
            };
            if !continues {
                return depth;
            }
        }
        self.containers.len()
    }

    fn continue_block(&mut self, block: Block, cursor: &Cursor) -> LineContext {
        match block {
            Block::Fence { marker, length } => {
                let closes = !cursor.is_indented_code()
                    && code_fence(cursor.text).is_some_and(|(closing, closing_length, info)| {
                        closing == marker
                            && closing_length >= length
                            && info.trim_matches(WHITESPACE).is_empty()
                    });
                if closes {
                    self.block = None;
                }
                LineContext::FencedCode
            }
            Block::Html(end_markers) => {
                if ends_html_block(cursor.text, end_markers) {
                    self.block = None;
                }
                LineContext::Nested
            }
        }
    }

    fn advance(&mut self, line: &str) -> LineContext {
        let mut cursor = Cursor::new(line);
        let is_blank_line = cursor.text.is_empty();
        let mut depth = self.continued_containers(&mut cursor);
        self.after_blank_line = is_blank_line;
        self.after_bare_marker = false;
        let continues_all = depth == self.containers.len();
        if continues_all && let Some(block) = self.block {
            return self.continue_block(block, &cursor);
        }
        self.block = None;
        // whether a new block here would interrupt a paragraph; text that goes
        // on lazily belongs to a container this line does not continue
        let mut interrupts_paragraph = self.in_paragraph && continues_all;

        loop {
            let parent_base = cursor.base;
            let container = if cursor.enter_quote() {
                Container::Quote
            } else if cursor.enter_list_item(interrupts_paragraph) {
                self.after_bare_marker = cursor.text.is_empty();
                Container::ListItem(cursor.base - parent_base)
            } else {
                break;
            };
            self.containers.truncate(depth);
            self.containers.push(container);
            self.in_paragraph = false;
            interrupts_paragraph = false;
            depth += 1;
        }

        let text = cursor.text;
        let may_start_block = !cursor.is_indented_code();
        if may_start_block && let Some((marker, length, _)) = code_fence(text) {
            self.block = Some(Block::Fence { marker, length });
        } else if may_start_block && let Some(end_markers) = html_block(text, interrupts_paragraph)
        {
            if !ends_html_block(text, end_markers) {
                self.block = Some(Block::Html(end_markers));
            }
        } else {
            let is_text = !text.is_empty()
                && !(may_start_block
                    && (is_atx_heading(text)
                        || is_thematic_break(text)
                        || (interrupts_paragraph && is_setext_underline(text))));
            if is_text {
                // a paragraph, which may also go on lazily, or indented code
                if !self.in_paragraph {
                    self.containers.truncate(depth);
                    self.in_paragraph = may_start_block;
                }
                return self.context();
            }
        }
        self.containers.truncate(depth);
        self.in_paragraph = false;
        match self.block {
            Some(Block::Fence { .. }) => LineContext::FencedCode,
            Some(Block::Html(_)) => LineContext::Nested,
            None => self.context(),
        }
    }
}

pub fn line_contexts(lines: &[&str]) -> Vec<LineContext> {
    let mut tracker = BlockTracker::default();
    lines.iter().map(|line| tracker.advance(line)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // one character per line: `F` fenced code, `N` nested, `.` top level
    fn contexts(lines: &[&str]) -> String {
        line_contexts(lines)
            .iter()
            .map(|context| match context {
                LineContext::TopLevel => '.',
                LineContext::Nested => 'N',
                LineContext::FencedCode => 'F',
            })
            .collect()
    }

    // Fence syntax

    #[test]
    fn a_backtick_fence_opens_and_closes_a_block() {
        // given
        let lines = ["```sh", "code", "```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFF.");
    }

    #[test]
    fn a_tilde_fence_may_have_backticks_in_its_info_string() {
        // given
        let lines = ["~~~ `sh`", "code", "~~~", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFF.");
    }

    #[test]
    fn a_fence_closes_only_with_its_own_marker_character() {
        // given
        let lines = ["```", "~~~", "```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFF.");
    }

    #[test]
    fn a_fence_closes_only_with_at_least_as_many_markers() {
        // given
        let lines = ["````", "```", "`````", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFF.");
    }

    #[test]
    fn a_fence_with_an_info_string_closes_nothing() {
        // given
        let lines = ["```", "```sh", "``` \t", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFF.");
    }

    #[test]
    fn a_fence_may_be_indented_by_three_spaces() {
        // given
        let lines = ["   ```", "code", "   ```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFF.");
    }

    #[test]
    fn a_fence_indented_by_four_spaces_or_a_tab_opens_nothing() {
        // given
        let lines = ["    ```", "text", "", "\t```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "....");
    }

    #[test]
    fn a_thematic_break_ends_a_paragraph() {
        // given
        let lines = ["text", "***", "<b>", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..NN");
    }

    #[test]
    fn a_closing_fence_indented_by_four_spaces_closes_nothing() {
        // given
        let lines = ["```", "    ```", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFF");
    }

    #[test]
    fn a_run_of_two_markers_opens_nothing() {
        // given
        let lines = ["``", "~~"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..");
    }

    #[test]
    fn triple_backtick_inline_code_opens_nothing() {
        // given
        let lines = ["```x```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..");
    }

    #[test]
    fn an_unclosed_fence_runs_to_the_end_of_the_document() {
        // given
        let lines = ["text", "```", "", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".FFF");
    }

    // List items

    #[test]
    fn a_fenced_block_ends_with_its_list_item() {
        // given
        let lines = ["- text", "  ```sh", "  code", "", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NFFF.");
    }

    #[test]
    fn a_fence_opens_on_the_line_of_its_list_marker() {
        // given
        let lines = ["- ```sh", "  code", "  ```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFF.");
    }

    #[test]
    fn a_plus_or_an_asterisk_starts_a_list_item() {
        // given
        // (bullet, line)
        let cases = [("plus", "+ ```"), ("asterisk", "* ```")];

        for (bullet, line) in cases {
            // when
            let contexts = contexts(&[line, "text"]);

            // then
            assert_eq!(contexts, "F.", "{bullet}");
        }
    }

    #[test]
    fn fence_indentation_counts_from_the_content_of_the_list_item() {
        // given
        let lines = ["1. step", "", "    ```sh", "   code", "   ```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NNFFF.");
    }

    #[test]
    fn a_fence_belongs_to_the_innermost_of_nested_list_items() {
        // given
        let lines = ["- a", "  1) b", "     ```", "  c", "", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NNFNN.");
    }

    #[test]
    fn a_tab_indents_the_content_of_a_list_item() {
        // given
        let lines = ["-\ttext", "", "\t```", "\tcode", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NNFF.");
    }

    #[test]
    fn content_far_behind_a_list_marker_is_indented_code() {
        // given
        let lines = ["-      ```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "N.");
    }

    #[test]
    fn content_four_spaces_behind_a_list_marker_is_no_indented_code() {
        // given
        let lines = ["-    ```", "  text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "F.");
    }

    #[test]
    fn a_paragraph_goes_on_lazily_below_its_list_item() {
        // given
        let lines = ["- text", "lazy", "  ```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NNF.");
    }

    #[test]
    fn a_blank_line_ends_a_list_item_without_content() {
        // given
        let lines = ["-", "", "  ```", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "N.FF");
    }

    #[test]
    fn a_blank_line_ends_only_the_innermost_item_without_content() {
        // given
        let lines = ["- -", "", "  text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NNN");
    }

    #[test]
    fn a_list_item_may_start_below_its_marker() {
        // given
        let lines = ["-", "  ```", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NF.");
    }

    #[test]
    fn a_numbered_item_interrupts_a_paragraph_only_from_1() {
        // given
        let lines = ["text", "2. ```", "text", "1. ```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "...F.");
    }

    #[test]
    fn a_list_marker_without_content_interrupts_no_paragraph() {
        // given
        let lines = ["text", "*", "  ```", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..FF");
    }

    #[test]
    fn a_later_item_of_a_numbered_list_may_have_any_number() {
        // given
        let lines = ["1. text", "2. ```", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NF.");
    }

    #[test]
    fn a_number_of_ten_digits_is_no_list_marker() {
        // given
        let lines = ["1234567890. text", "", "  ```", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..FF");
    }

    #[test]
    fn a_marker_without_a_space_behind_it_starts_no_list_item() {
        // given
        let lines = ["-text", "", "  ```", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..FF");
    }

    #[test]
    fn a_thematic_break_is_no_list_item() {
        // given
        let lines = ["* * *", "  ```", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".FF");
    }

    #[test]
    fn a_thematic_break_may_follow_other_markers() {
        // given
        let lines = ["- > - - -", "  >   ```", "  > code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NFF");
    }

    #[test]
    fn a_list_marker_indented_by_four_spaces_starts_no_list_item() {
        // given
        let lines = ["    - ```", "code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..");
    }

    #[test]
    fn indented_code_in_a_list_item_does_not_go_on_lazily() {
        // given
        let lines = ["text", "-     code", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".N.");
    }

    // Block quotes

    #[test]
    fn a_fenced_block_ends_with_its_block_quote() {
        // given
        let lines = ["> ```", "> code", "text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FF.");
    }

    #[test]
    fn a_fence_in_a_block_quote_closes_in_it() {
        // given
        let lines = ["> ```", "> code", "> ```", "> text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFFN");
    }

    #[test]
    fn a_list_item_in_a_block_quote_is_measured_from_the_quote() {
        // given
        let lines = ["> - ```", "   > text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FN");
    }

    #[test]
    fn a_quote_marker_indented_by_four_spaces_starts_no_block_quote() {
        // given
        let lines = ["    > ```", "> code"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".N");
    }

    #[test]
    fn a_fence_indented_by_four_spaces_in_a_block_quote_opens_nothing() {
        // given
        let lines = [">     ```", "> text"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NN");
    }

    // HTML blocks

    #[test]
    fn an_html_block_with_an_end_marker_lasts_until_it() {
        // given
        // (block, opening line, end marker)
        let cases = [
            ("pre element", "<PRE class='x'>", "</pre>"),
            ("script element", "<script>", "</script>"),
            ("style element", "<style>", "</style>"),
            ("textarea element", "<textarea>", "</textarea>"),
            ("upper-case end tag", "<pre>", "</PRE>"),
            ("comment", "<!-- text", "-->"),
            ("processing instruction", "<?php", "?>"),
            ("declaration", "<!DOCTYPE", ">"),
            ("CDATA section", "<![CDATA[", "]]>"),
        ];

        for (block, opening_line, end_marker) in cases {
            // when
            let contexts = contexts(&[opening_line, "", "```", end_marker, "```"]);

            // then
            assert_eq!(contexts, "NNNNF", "{block}");
        }
    }

    #[test]
    fn an_html_block_may_end_on_its_first_line() {
        // given
        let lines = ["<!-- text -->", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".F");
    }

    #[test]
    fn a_block_level_tag_hides_fences_until_the_next_blank_line() {
        // given
        let lines = ["<details>", "```", "", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NNNF");
    }

    #[test]
    fn a_block_level_tag_interrupts_a_paragraph() {
        // given
        // (kind of tag, tag)
        let cases = [
            ("opening tag", "<div>"),
            ("closing tag", "</details>"),
            ("upper-case tag", "<DIV>"),
        ];

        for (kind, tag) in cases {
            // when
            let contexts = contexts(&["text", tag, "```"]);

            // then
            assert_eq!(contexts, ".NN", "{kind}");
        }
    }

    #[test]
    fn a_lone_inline_tag_hides_fences_until_the_next_blank_line() {
        // given
        let lines = ["<b title=\"x\">", "```", "", "</b>", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NNNNN");
    }

    #[test]
    fn a_lone_inline_tag_interrupts_no_paragraph() {
        // given
        let lines = ["text", "<b>", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..F");
    }

    #[test]
    fn a_lone_inline_tag_in_a_new_list_item_interrupts_no_paragraph() {
        // given
        let lines = ["text", "- <b>", "  ```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".NN");
    }

    #[test]
    fn a_lone_inline_tag_directly_under_an_atx_heading_opens_an_html_block() {
        // given
        let lines = ["# title", "<b>", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".NN");
    }

    #[test]
    fn a_lone_inline_tag_directly_under_a_setext_heading_opens_an_html_block() {
        // given
        let lines = ["title", "===", "<b>", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..NN");
    }

    #[test]
    fn an_equals_run_without_a_paragraph_above_is_no_heading() {
        // given
        let lines = ["===", "<b>", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "..F");
    }

    #[test]
    fn an_inline_tag_with_text_behind_it_opens_no_html_block() {
        // given
        let lines = ["<b>text", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".F");
    }

    #[test]
    fn an_html_block_ends_with_its_list_item() {
        // given
        let lines = ["- <!-- text", "  ```", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "NNF");
    }

    #[test]
    fn an_html_opener_in_a_fenced_block_means_nothing() {
        // given
        let lines = ["```", "<!--", "```", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, "FFFF");
    }

    #[test]
    fn an_html_opener_indented_by_four_spaces_opens_nothing() {
        // given
        let lines = ["    <!--", "```"];

        // when
        let contexts = contexts(&lines);

        // then
        assert_eq!(contexts, ".F");
    }
}
