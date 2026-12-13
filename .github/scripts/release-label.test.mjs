import { test } from 'node:test';
import assert from 'node:assert/strict';
import { assertUnprivilegedPullRequest, loadWorkflow, runScript } from './workflow-script.mjs';

const { workflow, script } = loadWorkflow('release-label.yml');

const gate = (labels) => runScript(script, { LABELS: labels });

test('runs on pull_request without any token rights or checkout', () => {
  assertUnprivilegedPullRequest(workflow);
  assert.doesNotMatch(script, /\$\{\{/);
});

for (const labels of ['release:major', 'release:minor', 'release:patch', 'release:none', 'rust release:patch dependencies']) {
  test(`passes with ${JSON.stringify(labels)}`, () => {
    const result = gate(labels);
    assert.equal(result.status, 0, result.stdout + result.stderr);
  });
}

for (const labels of ['', 'dependencies rust', 'release:huge', 'release', 'xrelease:none', '*']) {
  test(`fails with ${JSON.stringify(labels)}`, () => {
    const result = gate(labels);
    assert.equal(result.status, 1, result.stdout + result.stderr);
    assert.match(result.stdout, /::error::Missing release label/);
  });
}
