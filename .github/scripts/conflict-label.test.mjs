import { test } from 'node:test';
import assert from 'node:assert/strict';
import { assertMetadataOnlyWorkflowRun, loadWorkflow, runScript } from './workflow-script.mjs';

const conflictLabel = loadWorkflow('conflict-label.yml');

// PR 104 is the gated one; PR 105 only a push to main re-checks.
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
  return runScript(conflictLabel.script, {
    GH_TOKEN: '',
    REPO: 'example/flashtrace',
    GITHUB_EVENT_NAME: 'workflow_run',
    HEAD_OWNER: 'contributor',
    HEAD_BRANCH: 'feature',
    TEST_MERGEABLE: 'true',
    TEST_HAS_LABEL: 'false',
    ...environment,
  }, githubMock);
}

const writes = (result) => result.stdout.split('\n').filter((line) => line.startsWith('write: '));

test('never checks out PR code or interpolates PR values under workflow_run', () => {
  assertMetadataOnlyWorkflowRun(conflictLabel);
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

test('skips label changes, which cannot cause or resolve conflicts', () => {
  assert.match(
    conflictLabel.workflow,
    /^ {4}if: github\.event_name == 'push' \|\| !contains\(fromJSON\('\["labeled","unlabeled"\]'\), github\.event\.workflow_run\.display_title\)$/m,
  );
});
