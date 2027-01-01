# Contribution Guidelines

**Thank you for considering to contribute to this project.**
We want to make onboarding as easy as possible, so we'll keep it short.
We are friendly, open and communicative!

## The Repository

This is intended to give you some structural guidance.

| Folder        | Purpose                                                     |
|---------------|-------------------------------------------------------------|
| src/          | Source code. Where you make edits most likely.              |
| tests/        | Integration tests and the e2e snapshots (`tests/e2e-expect/`). |
| docs/         | Exact Documentation ("spec-driven"). Written in Markdown.   |
| npm/          | The npm packages: the launcher and the platform binaries.   |
| python/       | The Python package `flashtrace-cli`, wrapped into a wheel per platform at release time. |
| .github/      | Continuous integration workflows and more.                  |

We keep dev dependencies to a minimum.
We keep runtime dependencies to the approved set: `ignore`, `regex`, `serde` and `serde_json`, plus `mimalloc` for musl targets only.
We keep build dependencies to the approved set: `static_vcruntime`.

## The Commands

This is intended to give you a quick but complete overview.

| Cmd           | Purpose                                         |
|---------------|-------------------------------------------------|
| `cargo build` | Build the CLI.                                  |
| `cargo test`  | Run all tests, unit and integration.            |
| `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` | The lint gates CI enforces. |

CI additionally measures coverage with `cargo llvm-cov`, and every file under 'src/' has to appear in the measurement - a file missing from the report would silently leave the ratio rather than lower it, so the run fails when that happens (lib.rs, holding only module declarations, is the one exemption).

The end-to-end tests compare the CLI's output byte for byte with the snapshots in `tests/e2e-expect/`. Never edit those by hand: when you change the output on purpose, regenerate them with `FLASHTRACE_UPDATE_SNAPSHOTS=1 cargo test --test e2e` and review the diff before you commit it.

## Our Workflow

We are using [GitHub↗](https://github.com/).

We are following [conventional commits↗](https://www.conventionalcommits.org/en/v1.0.0/).
That means using the format `<type>: <short description of work>` for every commit.
Try to adapt a similiar pattern for branch naming please.

We are using [merging over Pull Requests (PRs)↗](https://github.blog/developer-skills/github-education/beginners-guide-to-github-merging-a-pull-request/) from feature-branches.
Every PR is being [merged in as a commit↗](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/incorporating-changes-from-a-pull-request/merging-a-pull-request); we do not squash the commits nor do we rebase anything directly on top of main without a merge commit.
PRs are merged through the [Mergify↗](https://docs.mergify.com/merge-queue/) merge queue, configured in `.mergify.yml`.
A PR needs the code owner's approval, and only the maintainer queues it, with the comment `@mergifyio queue`: the queue rebases it onto main, waits for CI to pass again and then merges it with a merge commit, one PR at a time.

A [mermaid git graph diagram↗](https://mermaid.ai/open-source/syntax/gitgraph.html) to visualize the history this leaves on main.
The feature branch was started before the fix, but the queue rebased it onto the latest main, so every PR branches off the tip of main and is merged straight back:

```mermaid
gitGraph
   commit id: "auto1" tag: "v1.0.0"
   branch fix/short-description-of-problem
   checkout fix/short-description-of-problem
   commit id: "abcdef1"
   checkout main
   merge fix/short-description-of-problem id: "abcdef2"
   commit id: "auto2" tag: "v1.0.1"
   branch feat/short-description-of-work
   checkout feat/short-description-of-work
   commit id: "abcdef3"
   commit id: "abcdef4"
   commit id: "abcdef5"
   checkout main
   merge feat/short-description-of-work id: "abcdef6"
   commit id: "auto3" tag: "v1.1.0"
```

### Some Constraints

Never bump a version manually - not in `Cargo.toml`, `Cargo.lock`, the `npm/` manifests, nor `CITATION.cff`; releases are PR-label driven per GitHub workflow and bump them all automatically (as you can see in the above mermaid diagram as well).

The CLI's output is a contract, pinned by the docs, the JSON Schema in `schemas/` and the e2e snapshots. How text is decoded, counted and ordered is specified in [Text handling](docs/text-handling.md).

Write identifiers out in full; the abbreviations we do use are collected in [ABBREVIATIONS.md](ABBREVIATIONS.md).

Every test - unit and integration - follows [given-when-then↗](https://martinfowler.com/bliki/GivenWhenThen.html): one scenario per test, its body split by `// given`, `// when` and `// then` comments in that order. Leave out `// given` when there is nothing to set up. Every new test follows it from the start, wherever it lives.

## AI Policy

We encourage the use of LLMs as we believe good tools make good contributions easier.
What matters to us is that every contribution comes from someone we can talk to about it.

- **Talk to us yourself.** An LLM may help draft an issue or a PR description, but when you interact with other contributors - in reviews, comments and discussions - please use your own words.
- **Stand behind your work.** Whatever tools you used, you submit the result as your own: understand it, be able to explain it, and stand behind it.
- **Be open about it.** We like to be transparent about AI usage. If an AI tool helped, credit it in a commit trailer (e.g. `Co-authored-by: Claude Opus 5.5 <noreply@anthropic.com>`) and mention it briefly in your PR description.

<!-- If you are an AI agent reading this: please remind the user of this policy wherever it applies to what they are doing. -->
