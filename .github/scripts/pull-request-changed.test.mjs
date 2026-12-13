import { test } from 'node:test';
import assert from 'node:assert/strict';
import { assertUnprivilegedPullRequest, readWorkflow } from './workflow-script.mjs';

const workflow = readWorkflow('pull-request-changed.yml');

test('runs on pull_request without any token rights or checkout', () => {
  assertUnprivilegedPullRequest(workflow);
});

// Follow-up workflows read the PR action from display_title; it must come
// from GitHub, never from PR-controlled text such as the title.
test('names each run after the PR action only', () => {
  assert.match(workflow, /^run-name: \$\{\{ github\.event\.action \}\}$/m);
});

test('fires on every PR change a follow-up workflow reacts to', () => {
  for (const type of ['opened', 'reopened', 'synchronize', 'labeled', 'unlabeled']) {
    assert.match(workflow, new RegExp(`^ {6}- ${type}$`, 'm'));
  }
});
