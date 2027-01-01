/*
 * flashtrace: lightning-fast, reference-based requirement tracing.
 *
 * `ids` defines item IDs and references, `spec_items` the item semantics
 * shared by every specification format, `location` the source position
 * every located record carries, `defects` the defect taxonomy,
 * `errors` the user-facing error types, `markdown_blocks` the Markdown block
 * structure, `parse_markdown` the Markdown specification parser, `parse_spec`
 * the format dispatch, `languages` the comment grammars per file extension,
 * `parse_code` the comment-aware code tag scanner, `parsed_project` the
 * loading of the input files and the selection by tag, `analyze` the coverage
 * analysis and `paths` the lexical path helpers std lacks.
 */

pub mod analyze;
pub mod cli;
pub mod defects;
pub mod errors;
pub mod files;
pub mod ids;
pub mod languages;
pub mod location;
pub mod markdown_blocks;
pub mod parse_code;
pub mod parse_markdown;
pub mod parse_spec;
mod parsed_project;
pub mod paths;
pub mod report;
pub mod report_json;
pub mod spec_items;
