// Shared harness: runs a workflow's inline script under bash.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

const bash = process.platform === 'win32'
  ? join(process.env.ProgramFiles ?? String.raw`C:\Program Files`, 'Git', 'bin', 'bash.exe')
  : 'bash';

export function readWorkflow(fileName) {
  return readFileSync(new URL(`../workflows/${fileName}`, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
}

// The workflow's text and its single `run: |` script, unindented.
export function loadWorkflow(fileName) {
  const workflow = readWorkflow(fileName);
  const runBlocks = workflow.split('        run: |\n');
  if (runBlocks.length !== 2) {
    throw new Error(`${fileName}: expected one inline workflow script, found ${runBlocks.length - 1}`);
  }
  return { workflow, script: runBlocks[1].replace(/^ {10}/gm, '') };
}

// `prelude` typically mocks gh.
export function runScript(script, environment, prelude = '') {
  const result = spawnSync(bash, ['--noprofile', '--norc', '-s'], {
    input: prelude + script,
    encoding: 'utf8',
    timeout: 20_000,
    env: { ...process.env, ...environment },
  });
  assert.ifError(result.error);
  assert.equal(result.signal, null);
  return result;
}

// workflow_run runs with secrets and a write token: no PR content, and PR
// values only through env.
export function assertMetadataOnlyWorkflowRun({ workflow, script }) {
  assert.match(workflow, /^ {2}workflow_run:\n {4}workflows:\n {6}- Pull request changed\n/m);
  assert.doesNotMatch(workflow, /^ {2}pull_request(_target)?:$/m);
  assert.doesNotMatch(workflow, /actions\/(checkout|download-artifact)/);
  assert.doesNotMatch(script, /\$\{\{/);
}

// Fork PRs reach pull_request runs: no token rights, no PR code.
export function assertUnprivilegedPullRequest(workflow) {
  assert.match(workflow, /^ {2}pull_request:$/m);
  assert.doesNotMatch(workflow, /^ {2}(pull_request_target|workflow_run):$/m);
  assert.match(workflow, /^permissions: \{\}$/m);
  assert.doesNotMatch(workflow, /^ +permissions:/m);
  assert.doesNotMatch(workflow, /actions\/checkout/);
}
