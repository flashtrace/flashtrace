import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

// Exercise the actual inline gate script; it needs no GitHub access at all.
const workflow = readFileSync(new URL('../workflows/release-label.yml', import.meta.url), 'utf8')
  .replaceAll('\r\n', '\n');
const runBlocks = workflow.split('        run: |\n');
if (runBlocks.length !== 2) {
  throw new Error(`expected one inline workflow script, found ${runBlocks.length - 1}`);
}
const script = runBlocks[1].replace(/^ {10}/gm, '');
const bash = process.platform === 'win32'
  ? join(process.env.ProgramFiles ?? 'C:\\Program Files', 'Git', 'bin', 'bash.exe')
  : 'bash';

function gate(labels) {
  const result = spawnSync(bash, ['--noprofile', '--norc', '-s'], {
    input: script,
    encoding: 'utf8',
    timeout: 20_000,
    env: { ...process.env, LABELS: labels },
  });
  assert.ifError(result.error);
  assert.equal(result.signal, null);
  return result;
}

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
