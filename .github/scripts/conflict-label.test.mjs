import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

// Exercise the actual inline workflow with GitHub replaced by a strict mock.
// No credentials, checkout of PR code, or network calls are needed.
const workflow = readFileSync(new URL('../workflows/conflict-label.yml', import.meta.url), 'utf8')
  .replaceAll('\r\n', '\n');
const runBlocks = workflow.split('        run: |\n');
if (runBlocks.length !== 2) {
  throw new Error(`expected one inline workflow script, found ${runBlocks.length - 1}`);
}
const script = runBlocks[1].replace(/^ {10}/gm, '');
const bash = process.platform === 'win32'
  ? join(process.env.ProgramFiles ?? 'C:\\Program Files', 'Git', 'bin', 'bash.exe')
  : 'bash';

// PR 104 is the one the gate ran for; PR 105 is another open PR that only a
// push to main re-checks.
const githubMock = String.raw`
sleep() { :; }
gh() {
  case "$*" in
    api\ --method\ GET\ repos/example/flashtrace/pulls\ *)
      case "$*" in *\ head=contributor:feature\ *) printf '104\n' ;; esac
      ;;
    pr\ list*) printf '104\n105\n' ;;
    api\ repos/example/flashtrace/pulls/*) printf '%s\n' "$TEST_MERGEABLE" ;;
    api\ repos/example/flashtrace/issues/*/labels\ --jq*) printf '%s\n' "$TEST_HAS_LABEL" ;;
    api\ --silent\ --method\ POST*|api\ --silent\ --method\ DELETE*) printf 'write: %s\n' "$*" ;;
    *) echo "Unexpected GitHub call: $*" >&2; return 1 ;;
  esac
}
`;

function sync(environment = {}) {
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
      TEST_MERGEABLE: 'true',
      TEST_HAS_LABEL: 'false',
      ...environment,
    },
  });
  assert.ifError(result.error);
  assert.equal(result.signal, null);
  return result;
}

const writes = (result) => result.stdout.split('\n').filter((line) => line.startsWith('write: '));

// workflow_run hands a write token to the run, so the workflow must never
// fetch or execute the PR's code, and PR-controlled values reach the script
// only through env, never interpolated into it.
test('never checks out PR code or interpolates PR values under workflow_run', () => {
  assert.match(workflow, /^ {2}workflow_run:$/m);
  assert.doesNotMatch(workflow, /^ {2}pull_request(_target)?:$/m);
  assert.doesNotMatch(workflow, /actions\/(checkout|download-artifact)/);
  assert.doesNotMatch(script, /\$\{\{/);
});

test('labels the gated PR when it conflicts', () => {
  const result = sync({ TEST_MERGEABLE: 'false' });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(writes(result), ['write: api --silent --method POST repos/example/flashtrace/issues/104/labels -f labels[]=conflict']);
});

test('removes the label once the PR merges cleanly again', () => {
  const result = sync({ TEST_HAS_LABEL: 'true' });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(writes(result), ['write: api --silent --method DELETE repos/example/flashtrace/issues/104/labels/conflict']);
});

test('leaves a correctly labelled PR alone', () => {
  const result = sync({ TEST_MERGEABLE: 'false', TEST_HAS_LABEL: 'true' });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(writes(result), []);
});

test('a head without an open PR touches nothing', () => {
  const result = sync({ HEAD_BRANCH: 'closed-meanwhile', TEST_MERGEABLE: 'false' });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(writes(result), []);
});

test('a push to main re-checks every open PR', () => {
  const result = sync({ GITHUB_EVENT_NAME: 'push', HEAD_OWNER: '', HEAD_BRANCH: '', TEST_MERGEABLE: 'false' });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(writes(result).length, 2);
  assert.match(result.stdout, /issues\/105\/labels/);
});

test('fails naming the PRs whose mergeability never settled', () => {
  const result = sync({ GITHUB_EVENT_NAME: 'push', TEST_MERGEABLE: 'null' });
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stdout, /in time for PR\(s\): #104 #105/);
  assert.deepEqual(writes(result), []);
});
