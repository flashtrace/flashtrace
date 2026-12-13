import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

// Exercise the actual inline workflow with GitHub replaced by a strict mock.
// No credentials, checkout of PR code, or network calls are needed.
const workflow = readFileSync(new URL('../workflows/release-communicator.yml', import.meta.url), 'utf8')
  .replaceAll('\r\n', '\n');
const runBlocks = workflow.split('        run: |\n');
if (runBlocks.length !== 2) {
  throw new Error(`expected one inline workflow script, found ${runBlocks.length - 1}`);
}
const script = runBlocks[1].replace(/^ {10}/gm, '');
const bash = process.platform === 'win32'
  ? join(process.env.ProgramFiles ?? 'C:\\Program Files', 'Git', 'bin', 'bash.exe')
  : 'bash';

const githubMock = String.raw`
gh() {
  case "$*" in
    api\ repos/example/flashtrace/contents/Cargo.toml?ref=main*)
      if [ "$TEST_MANIFEST_FAILURE" = true ]; then
        echo 'manifest API failed' >&2
        return 1
      fi
      printf '%s' "$TEST_MANIFEST" | base64
      ;;
    api\ repos/example/flashtrace/commits/*/pulls*)
      printf '%s' "$TEST_MERGED_LABELS"
      ;;
    api\ --method\ GET\ repos/example/flashtrace/pulls\ *)
      # The open PR whose head the gate ran for; nothing for any other head.
      case "$*" in *\ head=contributor:feature\ *) printf '104\n' ;; esac
      ;;
    release\ list*) ;;
    pr\ list*)
      case "$*" in *--state\ open*) printf '104\n' ;; esac
      ;;
    pr\ view\ 104*) printf '%s' "$TEST_LABELS" ;;
    api\ repos/example/flashtrace/issues/104/comments*)
      printf '%s' "$TEST_COMMENT_ID"
      ;;
    api\ --silent\ --method\ POST*|api\ --silent\ --method\ PATCH*)
      for argument in "$@"; do last_argument=$argument; done
      printf '%s\n' "$last_argument"
      ;;
    *) echo "Unexpected GitHub call: $*" >&2; return 1 ;;
  esac
}
`;

function communicate(environment = {}) {
  const result = spawnSync(bash, ['--noprofile', '--norc', '-s'], {
    input: githubMock + script,
    encoding: 'utf8',
    timeout: 20_000,
    env: {
      ...process.env,
      GH_TOKEN: '',
      REPO: 'example/flashtrace',
      GITHUB_EVENT_NAME: 'workflow_run',
      HEAD_OWNER: 'contributor',
      HEAD_BRANCH: 'feature',
      GITHUB_SHA: 'merge-commit',
      TEST_MANIFEST: '[package]\nname = "flashtrace"\nversion = "1.2.3"\n',
      TEST_MANIFEST_FAILURE: 'false',
      TEST_LABELS: '',
      TEST_MERGED_LABELS: '',
      TEST_COMMENT_ID: '',
      ...environment,
    },
  });
  assert.ifError(result.error);
  assert.equal(result.signal, null);
  return result;
}

// workflow_run hands secrets and a write token to the run, so the workflow
// must never fetch or execute the PR's code, and PR-controlled values reach
// the script only through env, never interpolated into it.
test('never checks out PR code or interpolates PR values under workflow_run', () => {
  assert.match(workflow, /^ {2}workflow_run:$/m);
  assert.doesNotMatch(workflow, /^ {2}pull_request(_target)?:$/m);
  assert.doesNotMatch(workflow, /actions\/(checkout|download-artifact)/);
  assert.doesNotMatch(script, /\$\{\{/);
});

test('an unlabeled PR gets the warning comment without failing the run', () => {
  const result = communicate();
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /body=.*release-communicator/s);
  assert.match(result.stdout, /A release label is required/);
  assert.match(result.stdout, /Missing release label on PR\(s\): #104/);
});

test('a head without an open PR posts nothing', () => {
  const result = communicate({ HEAD_BRANCH: 'closed-meanwhile', TEST_LABELS: 'release:minor' });
  assert.equal(result.status, 0, result.stderr);
  assert.doesNotMatch(result.stdout, /body=/);
});

test('a branch name full of shell syntax stays data', () => {
  const result = communicate({ HEAD_BRANCH: 'feature";echo${IFS}injected;#', TEST_LABELS: 'release:minor' });
  assert.equal(result.status, 0, result.stderr);
  assert.doesNotMatch(result.stdout + result.stderr, /^injected$/m);
});

for (const [level, version] of [['major', '2.0.0'], ['minor', '1.3.0'], ['patch', '1.2.4']]) {
  test(`previews a ${level} release from Cargo.toml`, () => {
    const result = communicate({ TEST_LABELS: `release:${level}` });
    assert.equal(result.status, 0, result.stderr);
    assert.ok(result.stdout.includes(`version **1.2.3** will (most likely) be bumped to **${version}**`));
  });
}

test('release:none updates the existing comment without requiring a release', () => {
  const result = communicate({ TEST_LABELS: 'release:none', TEST_COMMENT_ID: '456' });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /will \*\*not\*\* trigger a release/);
  assert.match(result.stdout, /version stays at \*\*1\.2\.3\*\*/);
});

test('a push anticipates the merged release when refreshing PR previews', () => {
  const result = communicate({ GITHUB_EVENT_NAME: 'push', TEST_MERGED_LABELS: 'release:minor', TEST_LABELS: 'release:patch' });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /version \*\*1\.3\.0\*\* will .* bumped to \*\*1\.3\.1\*\*/);
});

test('a push warns about unlabeled PRs without failing main', () => {
  const result = communicate({ GITHUB_EVENT_NAME: 'push' });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Missing release label on PR\(s\): #104/);
});

test('a missing or unreadable manifest fails before posting a preview', () => {
  const result = communicate({ TEST_MANIFEST_FAILURE: 'true' });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /manifest API failed/);
  assert.doesNotMatch(result.stdout, /body=/);
});

// The package version is the one in the lines "[package]", 'name =
// "flashtrace"', 'version = "..."', in that order and adjacent; any other
// version line, before or after, belongs to something else.
const packageHeader = '[package]\nname = "flashtrace"\nversion = "1.2.3"\n';

for (const [description, manifest] of [
  ['a dependency table above [package]', `[dependencies.regex]\nversion = "1.11.0"\n\n${packageHeader}`],
  [
    'versions in other sections before and after it',
    `[workspace.package]\nversion = "9.9.9"\n\n${packageHeader}edition = "2024"\n\n[dev-dependencies.x]\nversion = "2.0.0"\n`,
  ],
  ['comments and blank lines above [package]', `# a licence header\n\n\n${packageHeader}`],
  ['CRLF line endings', packageHeader.replaceAll('\n', '\r\n')],
]) {
  test(`reads the package version despite ${description}`, () => {
    const result = communicate({ TEST_MANIFEST: manifest, TEST_LABELS: 'release:minor' });
    assert.equal(result.status, 0, result.stderr);
    assert.ok(result.stdout.includes('version **1.2.3** will (most likely) be bumped to **1.3.0**'));
  });
}

for (const [description, manifest] of [
  ['the version line before the name line', '[package]\nversion = "1.2.3"\nname = "flashtrace"\n'],
  ['a line between the name and the version', '[package]\nname = "flashtrace"\nedition = "2024"\nversion = "1.2.3"\n'],
  ['no [package] header', 'name = "flashtrace"\nversion = "1.2.3"\n'],
  ['another package name', '[package]\nname = "other"\nversion = "1.2.3"\n'],
  ['two package headers', `${packageHeader}\n${packageHeader}`],
  ['only a dependency carrying a version', '[dependencies.regex]\nversion = "1.11.0"\n'],
]) {
  test(`finds no package version with ${description}`, () => {
    const result = communicate({ TEST_MANIFEST: manifest, TEST_LABELS: 'release:minor' });
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stdout, /Expected a major.minor.patch package version/);
    assert.doesNotMatch(result.stdout, /body=/);
  });
}

for (const version of ['', 'invalid', '1.2.3-preview.1']) {
  test(`rejects a missing or unsupported package version: ${JSON.stringify(version)}`, () => {
    const result = communicate({ TEST_MANIFEST: `[package]\nname = "flashtrace"\nversion = "${version}"\n` });
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stdout, /Expected a major.minor.patch package version/);
    assert.doesNotMatch(result.stdout, /body=/);
  });
}
