import { test } from 'node:test';
import assert from 'node:assert/strict';
import { loadWorkflow, runScript } from './workflow-script.mjs';

// Exercise the actual inline gate script; it needs no GitHub access at all.
const { workflow, script } = loadWorkflow('release-label.yml');

const gate = (labels) => runScript(script, { LABELS: labels });

// The gate runs on plain pull_request, so PRs from forks reach it too; it
// must stay unable to write anything and must not touch the PR's code.
test('runs on pull_request without any token rights or checkout', () => {
  assert.match(workflow, /^ {2}pull_request:$/m);
  assert.doesNotMatch(workflow, /^ {2}(pull_request_target|workflow_run):$/m);
  assert.match(workflow, /^permissions: \{\}$/m);
  assert.doesNotMatch(workflow, /^ +permissions:/m);
  assert.doesNotMatch(workflow, /actions\/checkout/);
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
