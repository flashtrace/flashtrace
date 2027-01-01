# Example projects

Each directory except [command-line](command-line/) is a self-contained
project traceable with a plain `flashtrace` run; its README states what it
demonstrates.

- [basic](basic/) - the smallest complete setup: one Markdown requirement
  covered by one TypeScript item tag.
- [shortforms](shortforms/) - short-form `Needs`/`Covers` entries and a
  short-form code need, each completed from the item stating it.
- [multiplicity](multiplicity/) - one item needing several items of the same
  type, told apart by their group path, written in full and in short form and
  demanded from the code side too.
- [advanced](advanced/) - every Markdown keyword in every form it accepts:
  inline, bullet-list and table entries, a repeated list keyword, and a
  description under the ID or stated with the `Description` keyword.
- [revisions-and-forwarding](revisions-and-forwarding/) - exact multi-layer
  revisions, wildcard needs and a forwarding chain.
- [polyglot-web](polyglot-web/) - keyword tables, tag filtering and code tags
  across TypeScript, Python, SQL, HTML and Vue.
- [hyperglot](hyperglot/) - every file extension flashtrace knows, one file
  each exercising every comment form its grammar offers, grouped by shared
  grammar.
- [diagnostics](diagnostics/) - an intentionally defective project showing
  every defect and problem kind flashtrace reports.
- [command-line](command-line/) - not a project: the folder the end-to-end
  suite runs the command-line surface in (help text and usage errors).

The end-to-end suite (`tests/e2e.rs`) runs every example and verifies
its output byte-for-byte against the snapshots in [tests/e2e-expect/](../tests/e2e-expect/),
so the exact output flashtrace prints for each example can be read there.
