# Markdown items (`.md`, `.markdown`)

An item is defined by a line that contains nothing but its ID in backticks:

```markdown
### Login requires a valid session token
`req:auth/login#1`

The system only accepts requests that carry a valid session token.
A second line still belongs to the description.

Everything after the blank line above is informative and ignored.

Needs: impl:auth/login#1, utest:auth/login#1

Covers:
- feat:auth#1

Tags: Auth, Security
```

- **Title** - the heading directly above the ID line, either ATX (`#`-style) or setext (a paragraph underlined with `===` for level 1 or `---` for level 2). Only blank lines may sit between the heading and the ID; if any other text does, the item has *no* title. As in CommonMark, an ATX heading may be indented by up to three spaces, and a closing run of `#` preceded by whitespace is not part of the title: `## Login ##` is titled `Login`, while `# C#` keeps its `#`. In a list item or an HTML block, only an unindented `#` line counts as a heading above an ID; an indented one is ordinary text. A setext underline counts only when a paragraph line sits directly above it, so a thematic break, a table delimiter row, or a bullet list is not read as a heading. As in CommonMark, a setext heading folds its whole paragraph into the title, and those lines belong to the title alone - they never double as the previous item's description. In a multi-line title, each line is trimmed and the lines are joined with a single space - the whitespace a renderer shows for a soft line break; a line ending in two or more spaces spells a hard line break (CommonMark) and joins with a newline instead. A pipe alone does not make a line a table row: as in GFM, a pipe-carrying paragraph above an underline is a setext heading with the pipe in its text. Only a line inside an actual table (a header row followed by a matching delimiter row) is ruled out - see below. A keyword line, a forwarding line, or an ID line folded into a setext title is heading text like any other: it serves the heading, not its usual role - a keyword or forward is ignored, exactly as `# Covers: ...` is a heading, not a keyword. An ID line so folded cannot also define an item: with no blank line below it, the ID is part of the following paragraph's heading, so the tracer reports it and creates no item. Put a blank line under the ID to keep it a standalone definition.
- **Description** - the lines following the ID. A single blank line directly under the ID (before the description starts) is permitted. The description ends at the next blank line; everything after that is treated as informative text and skipped. A blank line holds nothing but whitespace, as [Text handling](text-handling.md) defines it.
- **Keywords** - after the description, an item may carry:
  - `Needs:` - the items required to cover this one. Because needs are explicit references, multiple needed items of the same type are possible. A need may use a [wildcard revision](revisions.md#wildcard-revisions) (e.g. `impl:auth/login#2.x`) to accept any matching downstream revision. A need may also be written **short**, dropping whatever the item stating it already fixes: the `[group/[group/]]name`, the `#<revision>`, or both are then taken from that item. Inside `req:auth/login#1`, the full ID `impl:auth/login#1` may be shortened to `impl#1` (name taken), `impl:auth/login` (revision taken), or just `impl` (both taken). Wildcard revisions work in the short form too (`impl#2.x`). Only the leading `<type>` is mandatory - so a bare type name is enough, and any plain word in a `Needs` entry is read as such a reference, not as prose.
  - `Covers:` - the items this item covers, at concrete revisions only. A `Covers` entry accepts the same short form as `Needs` (`feat`, `feat:auth`, `feat#2`), completed from this item's own `[group/]name` and revision; a wildcard revision stays rejected here.
  - `Tags:` - free-form tag names for additional grouping/filtering.

  Each keyword accepts a one-line comma-separated list, a bullet list (`-`, `*`, `+`) on the immediately following lines, or a table column (see below). The inline and bullet styles must not be mixed within one keyword. IDs may optionally be wrapped in backticks. A keyword may appear more than once in an item - on several keyword lines, in several table columns, or both; the entries of all its occurrences are merged into one list, in document order.

## Keyword entries from tables

A table column headed by a bare keyword name (`Needs`, `Covers`, or `Tags` - no colon) contributes each row's cell in that column as one entry:

```markdown
| Feature | Needs              | Covers      | Owner |
|---------|--------------------|-------------|-------|
| Login   | impl:auth/login#1  | feat:auth#1 | Alice |
| Logout  | impl:auth/logout#1 |             | Bob   |
```

- As in GitHub-flavored Markdown, the leading and trailing `|` of a row are optional, but every row must contain at least one `|`. The header row must be followed by a delimiter row with the same number of cells (dashes, alignment colons allowed) - a count mismatch degrades the block to plain text.
- The keyword column may sit at any position, and one table may combine several keyword columns. All other columns are ignored by the tracer.
- A cell holds at most one entry; empty (or missing) cells are skipped. Multiple entries simply mean multiple rows.
- A table whose header contains no keyword cell is ordinary informative text.
- A table extends to the first blank line, ATX heading, or thematic break (a `---` run of three or more dashes). As in GFM, the break ends the table as plain text: it is no row and it underlines no heading. A `===` run, a dash run too short for a break (`-`, `--`), or an item-definition line directly under a table row is instead swallowed as a single-cell row, exactly as GFM renders it: its text fills the row's first column, so it neither ends the table nor underlines a heading - nor defines an item. Put a blank line between a table and the next item's ID line to keep it a definition.
- A table cannot define an item: a cell that holds nothing but a backticked ID is not an item definition and is reported as a problem - this includes an ID line swallowed as a row. Cells in keyword columns are entries (optionally backticked) and are exempt; an invalid entry there flags the item as defective, located at the offending cell.

Like a keyword line, a keyword table may appear anywhere in the item's definition and terminates the description.

## Definition boundaries

An item's definition extends to the next ID line or heading. A heading, ATX or setext, ends it only where a renderer shows it at the top level of the document: one inside a list item belongs to that list item, and a `#` line or an underlined paragraph inside an HTML block (`<details>`, `<!-- ... -->`; see [Fenced code blocks](#fenced-code-blocks) for where such a block ends) is no heading at all, so keywords may follow either. An item with an empty `Needs` list terminates a tracing chain.

## Forwarding tags

A line containing nothing but a forwarding tag `[<source-id> --> <target-id>]` (optionally wrapped in backticks) redirects the source item's coverage obligation; see [Forwarding / delegation](forwarding.md). Such a line may appear anywhere outside a [fenced code block](#fenced-code-blocks) - inside an item's definition it is not part of the description.

## Fenced code blocks

The content of a fenced code block is example text, so the tracer ignores it: item definitions, headings, keywords, tables and forwarding tags in it have no effect. The examples on this page define no items, for instance.

A line is ignored exactly where a renderer shows it as fenced code, following CommonMark:

- A fence is a run of three or more backticks or tildes, indented by at most three spaces. The block ends at a run of the same character that is at least as long and has no text behind it. The text behind an opening backtick fence cannot contain a backtick, so a line like ```` ```x``` ```` is inline code and opens nothing.
- In a list item or block quote, indentation counts from where its content starts, and a fence may open on the line of the list marker itself. The fenced block ends with the list item or block quote at the latest, even when its closing fence is missing.
- Elsewhere, an unclosed fence runs to the end of the document: everything below it is ignored.
- No fence opens inside an HTML block, so the lines there are read like any other text, even if they stand between two fences. `<pre>`, `<script>`, `<style>`, `<textarea>`, `<!-- ... -->`, `<? ... ?>`, `<!X ... >` and `<![CDATA[ ... ]]>` last until their end marker. A block-level tag such as `<details>`, or a line holding nothing but one other complete tag, lasts until the next blank line. Put a blank line between `<details>` and a fence to have the block rendered, and ignored, as code.

For the item around it:

- A fenced block ends whatever a blank line would end: a description, a bullet list, a table, a setext heading's paragraph. It does not end the item's definition, so keywords may follow it. Directly under the ID it is skipped, and the description may start below it.
- A fenced block between a heading and an ID counts as other text: the item has no title.
